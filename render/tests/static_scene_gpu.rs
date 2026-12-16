//! Actual GPU readbacks; the same asynchronous acceptance bodies run on native and Chrome WebGPU.
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

use cell_3d::{asset::*, projection::*};
use cell_graphics::paint_image::ExternalImageId;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use db::{AssetId, BlobId};
use math::core::Affine3d;
use render::core::resource_budget::{
    ConsumerBudgetLimits, ConsumerKind, ResourceBudgetError, ResourceClass,
};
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
    RenderContext::new(instance, device, queue, None, None)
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
fn texture(pixels: [u8; 16]) -> TextureAsset {
    TextureAsset {
        encoding: cell_3d::asset::TextureEncoding::Raw,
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
    demand: cell_3d::display::ResourceDemand,
    verified_primitives: BTreeMap<PrimitiveKey, Arc<VerifiedPrimitive>>,
    generated_primitives: BTreeMap<GeneratedGeometryKey, Arc<VerifiedPrimitive>>,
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
    fn generated_primitive(&self, key: &GeneratedGeometryKey) -> Option<Arc<VerifiedPrimitive>> {
        self.generated_primitives.get(key).cloned()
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
                section_plane: None,
                id: DrawIdentity {
                    component: ProjectedComponentId::Author(ids.generate()),
                    node: local("node"),
                    primitive: local("primitive"),
                },
                entity: ProjectedEntityId::Author(ids.generate()),
                geometry: PrimitiveKey {
                    model,
                    primitive: local("primitive"),
                }
                .into(),
                world: world([1.; 3], [0., 0., 0.5]),
                material: Some(reference(material)),
                cast_shadows: false,
                receive_shadows: false,
                skin_palette: None,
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

    fn verified_inputs(&self) -> (Arc<VerifiedPrimitive>, Arc<VerifiedTextureMips>) {
        let block = |block: &DataBlock| self.source.blocks.get(&block.blob).map(Vec::as_slice);
        let geometry = self.source.models[&self.model]
            .decode_verified_primitive(&local("primitive"), 1024 * 1024, block)
            .unwrap();
        let mips = self.source.textures[&self.texture]
            .decode_verified_mips(1024 * 1024, block)
            .unwrap();
        (Arc::new(geometry), Arc::new(mips))
    }

    fn pbr_with_five_maps(alpha: AlphaMode, base_alpha: u8) -> Self {
        let mut fixture = Self::new(1);
        let mut material = MaterialAsset {
            model: MaterialModel::Pbr {
                base_color: [0., 1., 0., 1.],
                metallic: 0.2,
                roughness: 0.7,
                emissive: [0.2; 3],
                normal_scale: 1.,
                occlusion_strength: 1.,
                extensions: cell_3d::asset::PbrExtensions::NEUTRAL,
            },
            alpha,
            double_sided: false,
            textures: Vec::new(),
        };
        for (index, (usage, pixel, space, channels)) in [
            (
                TextureUsage::BaseColor,
                [255, 0, 0, base_alpha],
                ColorSpace::Srgb,
                TextureChannels::Rgba,
            ),
            (
                TextureUsage::MetallicRoughness,
                [0, 96, 32, 255],
                ColorSpace::Linear,
                TextureChannels::RoughnessGreenMetallicBlue,
            ),
            (
                TextureUsage::Normal,
                [128, 128, 255, 255],
                ColorSpace::Linear,
                TextureChannels::NormalRgbPositiveY,
            ),
            (
                TextureUsage::Occlusion,
                [204, 0, 0, 255],
                ColorSpace::Linear,
                TextureChannels::Red,
            ),
            (
                TextureUsage::Emissive,
                [20, 10, 0, 255],
                ColorSpace::Srgb,
                TextureChannels::Rgb,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let key = version(&mut fixture.ids);
            let pixels: [u8; 16] = pixel.repeat(4).try_into().unwrap();
            fixture.source.textures.insert(key, texture(pixels));
            fixture.source.heads.insert(key.asset, key);
            fixture
                .source
                .blocks
                .insert(BlobId::for_bytes(&pixels), pixels.to_vec());
            let mut map = binding(key);
            map.id = local(&format!("pbr-map-{index}"));
            map.usage = usage;
            map.color_space = space;
            map.channels = channels;
            material.textures.push(map);
        }
        material.validate().unwrap();
        fixture.source.materials.insert(fixture.material, material);
        fixture
    }

    /// Omitted payloads must never be fetched merely to validate their descriptor/UV binding.
    fn omit_texture_payloads_except(&mut self, retained: Option<TextureUsage>) {
        for map in &self.source.materials[&self.material].textures {
            if Some(map.usage) != retained {
                let key = self.source.resolve(&map.texture).unwrap();
                for block in &self.source.textures[&key].blocks {
                    self.source.blocks.remove(&block.blob);
                }
            }
        }
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn zero_scale_model_draw_is_hidden_until_animation_reveals_it() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut fixture = Fixture::new(1);
    fixture.projection.draws[0].world = world([0.; 3], [0., 0., 0.5]);
    let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    assert_eq!(renderer.stats().draws, 0);
    fixture.projection.draws[0].world = world([1.; 3], [0., 0., 0.5]);
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    assert_eq!(renderer.stats().draws, 1);
    validation(scope).await;
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn zero_scale_model_draw_is_hidden_until_animation_reveals_it_native() {
    pollster::block_on(zero_scale_model_draw_is_hidden_until_animation_reveals_it());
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
/// Delay only the logical completion receipt after a real GPU draw. This models an in-flight
/// frame while the resource replacement under test runs; every captured upload is a real buffer.
async fn pixels_with_delayed_completion(
    ctx: &RenderContext<'_>,
    renderer: &StaticSceneRenderer,
    view: &mut StaticSceneView,
    target: &ExternalImageTarget,
    extra: Option<&StaticSceneRenderer>,
) -> (Vec<u8>, render::core::resource_budget::FrameSubmission) {
    let mut commands = encoder(ctx);
    renderer
        .encode(view, &mut commands, target, camera(), [0.; 4])
        .unwrap();
    let mut pins = ctx.device_resources().new_frame().unwrap();
    renderer.pin_frame(&mut pins).unwrap();
    if let Some(other) = extra {
        other.pin_frame(&mut pins).unwrap();
    }
    view.pin_frame(&mut pins).unwrap();
    let buffer = copy(ctx, &mut commands, target);
    let completion = pins.submit().unwrap();
    ctx.queue().submit(Some(commands.finish()));
    (read(ctx, buffer).await, completion)
}
async fn existing_pixels(ctx: &RenderContext<'_>, target: &ExternalImageTarget) -> Vec<u8> {
    let mut commands = encoder(ctx);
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
async fn edge_antialiasing_softens_diagonals_and_preserves_flat_regions() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut fixture = Fixture::new(2);
    // Both sides of the silhouette are opaque, as in the runtime viewport.
    let black = fixture.add_material(unlit([0., 0., 0., 1.], AlphaMode::Opaque));
    let white = fixture.add_material(unlit([1.; 4], AlphaMode::Opaque));
    fixture.projection.draws[0].material = Some(reference(black));
    fixture.projection.draws[0].world = world([8., 8., 1.], [0., 0., 0.9]);
    fixture.projection.draws[1].material = Some(reference(white));
    let mut renderer = StaticSceneRenderer::new(&ctx, Default::default());
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    let mut view = StaticSceneView::new(&renderer, Default::default());
    let output = target(&ctx);
    let hard = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    assert_eq!(view.stats().display_draw_calls, 1);
    view.set_edge_antialiasing(true);
    let smooth = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    assert_eq!(view.stats().display_draw_calls, 1);
    assert_eq!(view.stats().aa_bytes, 0);

    near(at(&hard, 32, 32), [255; 4]);
    near(at(&hard, 2, 32), [0, 0, 0, 255]);
    // These rows intersect the two sloping sides, away from the tip and horizontal base.
    for columns in [0..32, 32..64] {
        let partially_covered_rows = |frame: &[u8]| {
            (14..52)
                .filter(|&y| {
                    columns
                        .clone()
                        .any(|x| (8..248).contains(&at(frame, x, y)[0]))
                })
                .count()
        };
        assert_eq!(partially_covered_rows(&hard), 0);
        let rows = partially_covered_rows(&smooth);
        assert!(
            rows >= 20,
            "only {rows} rows gained intermediate edge colors in {columns:?}"
        );
    }
    for y in 22..48 {
        for x in [2, 3, 30, 31, 32, 33, 60, 61] {
            assert_eq!(at(&smooth, x, y), at(&hard, x, y), "flat pixel ({x}, {y})");
        }
    }
    assert!(smooth.chunks_exact(4).all(|pixel| pixel[3] == 255));
    view.set_edge_antialiasing(false);
    assert_eq!(
        pixels(&ctx, &renderer, &mut view, &output, camera()).await,
        hard
    );

    // Resolve through the actual editor policy. This must supersede a previous
    // direct override, but must not apply lit material filtering to base color.
    use cell_3d::display::{DisplayPreset, DisplayRequest, QualityProfile, ViewPurpose};
    for quality in [
        QualityProfile::High,
        QualityProfile::Low,
        QualityProfile::Balanced,
    ] {
        let request = DisplayRequest {
            quality,
            shading: cell_3d::display::ShadingMode::UnlitTextured,
            lighting: cell_3d::display::LightingSource::None,
            shadows: false,
            tone_mapping: false,
            ..DisplayRequest::preset(DisplayPreset::EditPreview, ViewPurpose::SceneEdit)
        };
        ResolvedRenderPlan::resolve(request, Default::default(), Default::default())
            .unwrap()
            .apply_to_view(&renderer, &mut view)
            .unwrap();
        let frame = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
        let aa = quality != QualityProfile::Low;
        assert_eq!(&frame, if aa { &smooth } else { &hard });
        let split = quality == QualityProfile::High;
        assert_eq!(view.stats().display_draw_calls, if split { 2 } else { 1 });
        assert_eq!(
            view.stats().aa_bytes,
            if split {
                u64::from(WIDTH * HEIGHT) * 8
            } else {
                0
            }
        );
        assert_eq!(view.graph_pass_names().contains(&"Tonemap"), split);
        let stats = view.last_encoded_stats().unwrap();
        assert_eq!(stats.target_size, (WIDTH, HEIGHT));
        assert_eq!(stats.quality, Some(quality));
        assert_eq!(stats.filters.edge_antialiasing, aa);
        assert!(!stats.filters.high_quality_pbr && !stats.studio_ibl);
    }

    let mut constrained = StaticSceneView::new(
        &renderer,
        StaticViewLimits {
            max_hdr_bytes: u64::from(WIDTH * HEIGHT) * 8,
            ..Default::default()
        },
    );
    constrained.set_raster_quality(QualityProfile::High);
    assert_eq!(
        pixels(&ctx, &renderer, &mut constrained, &output, camera()).await,
        smooth
    );
    assert_eq!(constrained.stats().display_draw_calls, 1);
    assert_eq!(constrained.stats().aa_bytes, 0);
    assert!(constrained.stats().filters.edge_antialiasing);
    assert!(!constrained.graph_pass_names().contains(&"Tonemap"));
    validation(scope).await;
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn edge_antialiasing_softens_diagonals_and_preserves_flat_regions_native() {
    pollster::block_on(edge_antialiasing_softens_diagonals_and_preserves_flat_regions());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn selection_takes_priority_over_warm_high_quality_antialiasing() {
    use cell_3d::display::QualityProfile;

    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let fixture = Fixture::new(1);
    let mut renderer = StaticSceneRenderer::new(&ctx, Default::default());
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    let post_bytes = u64::from(WIDTH * HEIGHT) * 8;
    let mut view = StaticSceneView::new(
        &renderer,
        StaticViewLimits {
            // Room for HDR plus either the High AA intermediate or the selection masks.
            max_hdr_bytes: post_bytes * 2,
            ..Default::default()
        },
    );
    view.set_raster_quality(QualityProfile::High);
    let output = target(&ctx);
    let baseline = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    assert_eq!(view.stats().display_draw_calls, 2);
    assert_eq!(view.stats().aa_bytes, post_bytes);

    let mut environment =
        StaticEnvironment::editor(math::Vec2::new(WIDTH as f32, HEIGHT as f32), 5.);
    environment.grid = false;
    environment.sky = false;
    let selected = BTreeMap::from([(
        fixture.projection.draws[0].id.clone(),
        SceneHighlight::Selected,
    )]);
    let mut commands = encoder(&ctx);
    renderer
        .encode_with_editor_overlay(
            &mut view,
            &mut commands,
            StaticSceneFrame {
                target: &output,
                camera: camera(),
                clear: [0.; 4],
            },
            &environment,
            &StaticEditorOverlay {
                highlights: Some(&selected),
                transforms: &BTreeMap::new(),
                gizmo: None,
            },
        )
        .unwrap();
    assert_eq!(view.stats().display_draw_calls, 1);
    assert_eq!(view.stats().aa_bytes, 0);
    assert_eq!(view.stats().highlight_bytes, post_bytes);
    assert!(!view.graph_pass_names().contains(&"Tonemap"));
    let mut pins = ctx.device_resources().new_frame().unwrap();
    renderer.pin_frame(&mut pins).unwrap();
    view.pin_frame(&mut pins).unwrap();
    let selected = copy(&ctx, &mut commands, &output);
    ctx.device_resources()
        .submit_tracked(commands.finish(), pins)
        .unwrap();
    let selected = read(&ctx, selected).await;
    assert!(at(&selected, 14, 32)[3] > at(&baseline, 14, 32)[3]);

    assert_eq!(
        pixels(&ctx, &renderer, &mut view, &output, camera()).await,
        baseline
    );
    assert_eq!(view.stats().display_draw_calls, 2);
    assert_eq!(view.stats().aa_bytes, post_bytes);
    assert_eq!(view.stats().highlight_bytes, 0);
    assert!(view.graph_pass_names().contains(&"Tonemap"));
    validation(scope).await;
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn selection_takes_priority_over_warm_high_quality_antialiasing_native() {
    pollster::block_on(selection_takes_priority_over_warm_high_quality_antialiasing());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn high_quality_white_furnace_returns_missing_conductor_energy() {
    use cell_3d::display::QualityProfile;
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut fixture = Fixture::new(1);
    let metal = fixture.add_material(MaterialAsset {
        model: MaterialModel::Pbr {
            base_color: [1.; 4],
            metallic: 1.,
            roughness: 1.,
            emissive: [0.; 3],
            normal_scale: 1.,
            occlusion_strength: 1.,
            extensions: cell_3d::asset::PbrExtensions::NEUTRAL,
        },
        alpha: AlphaMode::Opaque,
        double_sided: false,
        textures: vec![],
    });
    fixture.projection.draws[0].material = Some(reference(metal));
    let mut renderer = StaticSceneRenderer::new(&ctx, Default::default());
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    let mut view = StaticSceneView::new(&renderer, Default::default());
    let output = target(&ctx);
    let env =
        PreparedEnvironment::prepare(4, 2, &[[1.; 3]; 8], Default::default(), &|| false).unwrap();
    renderer
        .set_environment_image(&mut view, Some((&env, StudioEnvironment::default())))
        .unwrap();
    view.set_shading(ShadingSettings {
        mode: ShadingMode::Scene,
        exposure: 1.,
        tone_mapping: false,
    });
    view.set_raster_quality(QualityProfile::Balanced);
    let single = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    near(at(&single, 32, 32), [179, 179, 179, 255]);
    view.set_raster_quality(QualityProfile::High);
    let multi = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    near(at(&multi, 32, 32), [255; 4]);
    let stats = view.last_encoded_stats().unwrap();
    assert!(stats.studio_ibl && stats.filters.edge_antialiasing && stats.filters.high_quality_pbr);
    view.set_raster_quality(QualityProfile::Balanced);
    assert_eq!(
        pixels(&ctx, &renderer, &mut view, &output, camera()).await,
        single
    );
    validation(scope).await;
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn high_quality_white_furnace_returns_missing_conductor_energy_native() {
    pollster::block_on(high_quality_white_furnace_returns_missing_conductor_energy());
}

async fn gpu_skin_palette_blends_joint_streams_and_deforms_geometry_native_async() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut fixture = Fixture::new(1);
    let (model, bytes, translated_joint) = skinned_triangle();
    fixture
        .source
        .blocks
        .insert(BlobId::for_bytes(&bytes), bytes);
    fixture.source.models.insert(fixture.model, model);
    fixture.projection.draws[0].skin_palette = Some(vec![
        [
            [1., 0., 0., 0.],
            [0., 1., 0., 0.],
            [0., 0., 1., 0.],
            [0., 0., 0., 1.],
        ],
        translated_joint,
    ]);
    let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    let output = target(&ctx);
    let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
    let pixels = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    near(at(&pixels, 40, 32), [255, 0, 0, 255]);
    assert_eq!(renderer.stats().draws, 1);
    validation(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn gpu_skin_palette_blends_joint_streams_and_deforms_geometry_native() {
    pollster::block_on(gpu_skin_palette_blends_joint_streams_and_deforms_geometry_native_async());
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
    assert_eq!(view.stats().instance_upload_bytes, 1000 * 112);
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
            0 => failed.draws[0].geometry.model_mut().unwrap().model = version(&mut fixture.ids),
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
                failed.draws[0].geometry.model_mut().unwrap().model = key;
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
            budget_fixture.projection.draws[0]
                .geometry
                .model_mut()
                .unwrap()
                .model = key;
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
        draw.geometry.model_mut().unwrap().model = key;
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
    fixture.projection.draws[0]
        .geometry
        .model_mut()
        .unwrap()
        .model = fixture.model;
    fixture.projection.draws[0].world = world([1.; 3], [0., 0., 0.5]);
    let pbr = fixture.add_material(MaterialAsset {
        model: MaterialModel::Pbr {
            base_color: [0., 0., 1., 1.],
            metallic: 1.,
            roughness: 0.2,
            emissive: [10., 0., 0.],
            normal_scale: 1.,
            occlusion_strength: 1.,
            extensions: cell_3d::asset::PbrExtensions::NEUTRAL,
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
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    assert!(renderer.diagnostics().is_empty());
    // The floating texture head was replaced with four quadrants above. The center lookup
    // selects yellow; multiplying a second mesh-UV red sample incorrectly used to hide it.
    let matcap_pixels = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    near(at(&matcap_pixels, 32, 32), [255, 255, 0, 255]);
    assert_ne!(matcap_pixels, pbr_pixels);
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

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn editor_environment_empty_grid_depth_and_encoder_order_have_real_pixels() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
    let a = target(&ctx);
    let b = target(&ctx);
    let c = target(&ctx);
    let size = math::Vec2::new(WIDTH as f32, HEIGHT as f32);
    let orbit = OrbitCamera::default();
    let camera = orbit.camera_with_minimum_far(size, 250.).unwrap();
    let settings = StaticEnvironment::editor(size, orbit.distance());
    let mut sky = settings;
    sky.grid = false;
    let mut commands = encoder(&ctx);
    renderer
        .encode_with_environment(&mut view, &mut commands, &a, camera, [0.; 4], &settings)
        .unwrap();
    assert_eq!(view.stats().instances, 0);
    assert_eq!(view.stats().environment_draw_calls, 2);
    let grid = copy(&ctx, &mut commands, &a);
    renderer
        .encode_with_environment(&mut view, &mut commands, &b, camera, [0.; 4], &sky)
        .unwrap();
    let sky_pixels = copy(&ctx, &mut commands, &b);
    renderer
        .encode(&mut view, &mut commands, &c, camera, [0.; 4])
        .unwrap();
    assert_eq!(view.stats().environment_draw_calls, 0);
    let clear = copy(&ctx, &mut commands, &c);
    ctx.queue().submit(Some(commands.finish()));
    let grid = read(&ctx, grid).await;
    let sky_pixels = read(&ctx, sky_pixels).await;
    assert!(read(&ctx, clear).await.iter().all(|&v| v == 0));
    assert!(grid.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
    assert_ne!(at(&sky_pixels, 32, 2), at(&sky_pixels, 32, 60));
    let differences = grid
        .as_chunks::<4>()
        .0
        .iter()
        .zip(sky_pixels.as_chunks::<4>().0.iter())
        .filter(|(a, b)| a != b)
        .count();
    assert!(
        differences > 60,
        "grid must produce visible pixels: {differences}"
    );

    // A large finite/infinite-far matrix must not unproject z=1 into a NaN sky.
    let matrix = math::core::Mat4::perspective_rh(0.8, 1., 0.1, 1e8).mul_mat4(
        &math::core::Mat4::look_at_rh(
            math::Point3::new(3., 3., 3.),
            math::Point3::new(0., 0., 0.),
            math::Vec3::Y,
        ),
    );
    let huge_far = StaticCamera {
        view_projection: matrix.to_cols_array_2d(),
        ..camera
    };
    let mut commands = encoder(&ctx);
    renderer
        .encode_with_environment(&mut view, &mut commands, &a, huge_far, [0.; 4], &settings)
        .unwrap();
    let huge = copy(&ctx, &mut commands, &a);
    let old_stats = view.stats();
    let invalid = StaticEnvironment {
        spacing: 0.,
        ..settings
    };
    assert!(
        renderer
            .encode_with_environment(&mut view, &mut commands, &a, camera, [0.; 4], &invalid)
            .is_err()
    );
    assert_eq!(view.stats(), old_stats);
    let after = copy(&ctx, &mut commands, &a);
    ctx.queue().submit(Some(commands.finish()));
    let huge = read(&ctx, huge).await;
    assert_eq!(huge, read(&ctx, after).await);
    assert!(
        huge.as_chunks::<4>()
            .0
            .iter()
            .all(|p| p[3] == 255 && p.iter().take(3).any(|&v| v > 10))
    );

    // Opaque geometry in front of the reference plane must cover grid lines at its center.
    let mut fixture = Fixture::new(1);
    fixture.projection.draws[0].world = world([1.; 3], [0., 0., 1.]);
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    let camera = StaticCamera {
        view_projection: [
            [1., 0., 0., 0.],
            [0., 1., 0., 0.],
            [0., 0., -0.4, 0.],
            [0., 0., 0.5, 1.],
        ],
        origin: [0.; 3],
        forward: [0., 0., -1.],
    };
    let settings = StaticEnvironment {
        plane: GridPlane::Xy,
        spacing: 0.5,
        fade_distance: 10.,
        ..settings
    };
    let mut commands = encoder(&ctx);
    renderer
        .encode_with_environment(&mut view, &mut commands, &a, camera, [0.; 4], &settings)
        .unwrap();
    let front = copy(&ctx, &mut commands, &a);
    ctx.queue().submit(Some(commands.finish()));
    near(at(&read(&ctx, front).await, 32, 32), [255, 0, 0, 255]);
    validation(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn editor_environment_empty_grid_depth_and_encoder_order_have_real_pixels_native() {
    pollster::block_on(editor_environment_empty_grid_depth_and_encoder_order_have_real_pixels());
}

/// Exercise document-owned bindings through the real projector before GPU preparation.
/// The original fixtures above intentionally test the renderer's lower-level draw contract.
mod material_bindings_gpu {
    use super::*;
    use cell_3d::document::*;

    const SURFACE: &str = "slot:surface";
    const UNUSED: &str = "slot:unused";
    const RED: [u8; 4] = [255, 0, 0, 255];
    const GREEN: [u8; 4] = [0, 255, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];
    const YELLOW: [u8; 4] = [255, 255, 0, 255];
    const WHITE: [u8; 4] = [255; 4];

    struct BindingFixture {
        ids: SequenceIdGenerator,
        source: Source,
        scene: SceneDocument,
        resources: SceneProjectionResources,
        model: ResourceVersion,
        prefab: ResourceVersion,
        definition_entity: SceneEntityId,
        definition_renderer: SceneComponentId,
        instance_components: [SceneComponentId; 2],
        instances: [PrefabInstanceId; 2],
        red: ResourceVersion,
        green: ResourceVersion,
        blue: ResourceVersion,
    }

    impl BindingFixture {
        fn new() -> Self {
            let mut ids = SequenceIdGenerator::new(71_000_000);
            let model = version(&mut ids);
            let prefab = version(&mut ids);
            let red = version(&mut ids);
            let green = version(&mut ids);
            let blue = version(&mut ids);
            let mut source = Source::default();
            for (key, color) in [
                (red, [1., 0., 0., 1.]),
                (green, [0., 1., 0., 1.]),
                (blue, [0., 0., 1., 1.]),
            ] {
                source
                    .materials
                    .insert(key, unlit(color, AlphaMode::Opaque));
                source.heads.insert(key.asset, key);
            }
            let (mut document, bytes) = triangle();
            document.meshes[0].primitives[0].material_slot = Some(local(SURFACE));
            // A distinct, unused slot makes positional/default lookup errors observable after
            // Vec reordering. Persistent identity is the LocalId, including for unused slots.
            document.material_slots = vec![
                MaterialSlot {
                    id: local(SURFACE),
                    material: Some(reference(red)),
                },
                MaterialSlot {
                    id: local(UNUSED),
                    material: Some(reference(blue)),
                },
            ];
            document.validate().unwrap();
            source.blocks.insert(BlobId::for_bytes(&bytes), bytes);
            source.models.insert(model, document.clone());
            let mut definition = PrefabDocument::new(prefab.asset, "Shared triangle");
            let definition_entity = definition.root;
            let definition_renderer = definition
                .scene
                .add_component(
                    &mut ids,
                    definition_entity,
                    SceneComponentKind::MeshRenderer {
                        model: model.asset,
                        material_bindings: vec![],
                        cast_shadows: false,
                        receive_shadows: false,
                    },
                )
                .unwrap();
            let mut scene = SceneDocument::new("Material GPU acceptance");
            let entities = [-0.5, 0.5].map(|x| {
                let entity = scene
                    .instantiate_prefab(&mut ids, None, prefab.asset, "Instance")
                    .unwrap();
                scene
                    .set_transform(
                        entity,
                        SceneTransform {
                            translation: [x, 0., 0.5],
                            scale: [0.45, 0.75, 1.],
                            ..Default::default()
                        },
                    )
                    .unwrap();
                entity
            });
            let instances = entities.map(|entity| {
                scene.entities[&entity]
                    .prefab_source
                    .as_ref()
                    .unwrap()
                    .instance
            });
            let instance_components = entities.map(|entity| {
                scene.entities[&entity]
                    .components
                    .iter()
                    .copied()
                    .find(|component| {
                        matches!(
                            scene.components[component].kind,
                            SceneComponentKind::PrefabInstance { .. }
                        )
                    })
                    .unwrap()
            });
            Self {
                ids,
                source,
                scene,
                model,
                prefab,
                definition_entity,
                definition_renderer,
                instance_components,
                instances,
                red,
                green,
                blue,
                resources: SceneProjectionResources {
                    models: BTreeMap::from([(
                        model.asset,
                        Arc::new(Versioned {
                            version: model,
                            document,
                        }),
                    )]),
                    prefabs: BTreeMap::from([(
                        prefab.asset,
                        Arc::new(Versioned {
                            version: prefab,
                            document: definition,
                        }),
                    )]),
                    gaussians: BTreeMap::new(),
                    generated: BTreeMap::new(),
                },
            }
        }

        fn set_definition(&mut self, value: Option<Option<AssetRef>>) {
            let mut document = self.resources.prefabs[&self.prefab.asset].document.clone();
            let SceneComponentKind::MeshRenderer {
                material_bindings, ..
            } = &mut document
                .scene
                .components
                .get_mut(&self.definition_renderer)
                .unwrap()
                .kind
            else {
                panic!("Definition renderer")
            };
            let next: Vec<_> = value
                .into_iter()
                .map(|material| MeshMaterialBinding {
                    model: self.model.asset,
                    slot: local(SURFACE),
                    material,
                })
                .collect();
            if *material_bindings == next {
                return;
            }
            *material_bindings = next;
            document.validate().unwrap();
            // Changed immutable Definition bytes always receive a new resource version.
            self.prefab.revision = self.ids.generate();
            self.resources.prefabs.insert(
                self.prefab.asset,
                Arc::new(Versioned {
                    version: self.prefab,
                    document,
                }),
            );
        }

        fn set_instance(&mut self, instance: usize, value: Option<Option<AssetRef>>) {
            let SceneComponentKind::PrefabInstance {
                material_bindings, ..
            } = &mut self
                .scene
                .components
                .get_mut(&self.instance_components[instance])
                .unwrap()
                .kind
            else {
                panic!("Scene instance")
            };
            *material_bindings = value
                .into_iter()
                .map(|material| PrefabMaterialBinding {
                    prefab: self.prefab.asset,
                    entity: self.definition_entity,
                    component: self.definition_renderer,
                    model: self.model.asset,
                    slot: local(SURFACE),
                    material,
                })
                .collect();
        }

        fn advance_blue_head(&mut self) -> ResourceVersion {
            let next = ResourceVersion {
                asset: self.blue.asset,
                revision: self.ids.generate(),
            };
            self.source
                .materials
                .insert(next, unlit([1., 1., 0., 1.], AlphaMode::Opaque));
            self.source.heads.insert(next.asset, next);
            next
        }

        fn reorder_model_slots(&mut self) {
            let mut document = self.source.models[&self.model].clone();
            document.material_slots.reverse();
            document.validate().unwrap();
            // Reordering serialized Model bytes changes its immutable version. Retain the old
            // source document intact; a geometry upload at this boundary is expected.
            self.model.revision = self.ids.generate();
            self.source.models.insert(self.model, document.clone());
            self.resources.models.insert(
                self.model.asset,
                Arc::new(Versioned {
                    version: self.model,
                    document,
                }),
            );
        }

        fn material(&self, projection: &SceneProjection, instance: usize) -> Option<AssetRef> {
            let component = ProjectedComponentId::Prefab {
                instance: self.instances[instance],
                component: self.definition_renderer,
            };
            let draws: Vec<_> = projection
                .draws
                .iter()
                .filter(|draw| draw.id.component == component)
                .collect();
            assert_eq!(draws.len(), 1);
            assert_eq!(draws[0].geometry.model().unwrap().model, self.model);
            draws[0].material
        }
    }

    struct Observation {
        projection: SceneProjection,
        rgba: Vec<u8>,
        resources: StaticSceneStats,
        view: StaticViewStats,
        block_reads: usize,
        changed: [usize; 2],
    }

    fn changed_halves(before: &[u8], after: &[u8]) -> [usize; 2] {
        assert_eq!(before.len(), after.len());
        let mut changed = [0; 2];
        for (index, (a, b)) in before
            .as_chunks::<4>()
            .0
            .iter()
            .zip(after.as_chunks::<4>().0.iter())
            .enumerate()
        {
            if a != b {
                changed[usize::from(index % WIDTH as usize >= WIDTH as usize / 2)] += 1;
            }
        }
        changed
    }

    async fn observe(
        phase: &str,
        fixture: &BindingFixture,
        ctx: &RenderContext<'_>,
        renderer: &mut StaticSceneRenderer,
        view: &mut StaticSceneView,
        output: &ExternalImageTarget,
        before: Option<&Observation>,
    ) -> Observation {
        let projection = project_static_scene(
            &fixture.scene,
            &fixture.resources,
            ProjectionLimits::default(),
            &|| false,
        )
        .unwrap();
        assert_eq!(
            (projection.draws.len(), projection.unique_primitives),
            (2, 1)
        );
        assert_eq!(projection.draws[0].geometry, projection.draws[1].geometry);
        fixture.source.reads.set(0);
        renderer.update(&projection, &fixture.source).unwrap();
        let resources = renderer.stats();
        let rgba = pixels(ctx, renderer, view, output, camera()).await;
        let view_stats = view.stats();
        let block_reads = fixture.source.reads.get();
        let changed = before.map_or([0; 2], |before| changed_halves(&before.rgba, &rgba));
        assert_eq!(
            (resources.draws, resources.geometries, resources.textures),
            (2, 1, 0)
        );
        assert_eq!((view_stats.instances, view_stats.triangles), (2, 2));
        // Keep an independent byte contract for the WGSL Camera/Light layout: two mat4s,
        // nine vec4s (pose, shading/studio, display/rect, grounded dome/center, wire color),
        // and 96 lights of four vec4s each.
        let camera_upload_bytes = (2 * 16 + 9 * 4 + 96 * 4 * 4) * size_of::<f32>() as u64;
        // Each of the two Instance records contains a mat4 and a padded 3x3 normal matrix.
        let instance_upload_bytes = 2 * (16 + 3 * 4) * size_of::<f32>() as u64;
        // Zero geometry uploads do not mean a zero-transfer frame.
        assert_eq!(
            (
                view_stats.instance_upload_bytes,
                view_stats.camera_upload_bytes
            ),
            (instance_upload_bytes, camera_upload_bytes)
        );
        let message = format!(
            "D2i4_MATERIAL_METRICS {{\"phase\":\"{phase}\",\"model_revision\":\"{}\",\"has_previous\":{},\"draws\":{},\"geometries\":{},\"materials\":{},\"textures\":{},\"geometry_bytes\":{},\"geometry_upload_bytes\":{},\"texture_upload_bytes\":{},\"material_upload_bytes\":{},\"source_block_reads\":{block_reads},\"draw_calls\":{},\"instances\":{},\"triangles\":{},\"instance_upload_bytes\":{},\"camera_upload_bytes\":{},\"left_rgba\":{:?},\"right_rgba\":{:?},\"left_changed_pixels\":{},\"right_changed_pixels\":{}}}",
            fixture.model.revision,
            before.is_some(),
            resources.draws,
            resources.geometries,
            resources.materials,
            resources.textures,
            resources.geometry_bytes,
            resources.geometry_upload_bytes,
            resources.texture_upload_bytes,
            resources.material_upload_bytes,
            view_stats.draw_calls,
            view_stats.instances,
            view_stats.triangles,
            view_stats.instance_upload_bytes,
            view_stats.camera_upload_bytes,
            at(&rgba, 16, 32),
            at(&rgba, 48, 32),
            changed[0],
            changed[1],
        );
        #[cfg(target_arch = "wasm32")]
        wasm_bindgen_test::console_log!("{}", message);
        #[cfg(not(target_arch = "wasm32"))]
        eprintln!("{message}");
        Observation {
            projection,
            rgba,
            resources,
            view: view_stats,
            block_reads,
            changed,
        }
    }

    fn assert_pixels(observation: &Observation, expected: [[u8; 4]; 2]) {
        near(at(&observation.rgba, 16, 32), expected[0]);
        near(at(&observation.rgba, 48, 32), expected[1]);
    }

    // The production MaterialUniform has an independently asserted 432-byte ABI.
    // Assert exactly one record per miss (or a proved shared hit), never a byte ceiling.
    // The former 240-byte literal predated optical fields and seven UV coordinates.
    const MATERIAL_UNIFORM_BYTES: u64 = 432;

    fn assert_material_only(observation: &Observation, material_upload: u64) {
        assert_eq!(observation.resources.geometry_upload_bytes, 0);
        assert_eq!(observation.resources.texture_upload_bytes, 0);
        let actual = observation.resources.material_upload_bytes;
        assert!(actual == 0 || actual == material_upload);
        if actual == 0 && material_upload > 0 {
            assert!(observation.resources.shared_material_hits > 0);
        }
        assert_eq!(
            observation.block_reads, 0,
            "material bindings must reuse decoded geometry"
        );
    }

    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
    async fn projected_three_state_bindings_isolate_pixels_and_share_geometry() {
        let ctx = context().await;
        let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
        let mut fixture = BindingFixture::new();
        let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
        let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
        let output = target(&ctx);
        let red = reference(fixture.red);
        let green = reference(fixture.green);
        let blue = reference(fixture.blue);
        let phases = [
            (
                "model_default",
                None,
                None,
                [Some(red), Some(red)],
                [RED, RED],
                MATERIAL_UNIFORM_BYTES,
            ),
            (
                "definition_override",
                Some(Some(green)),
                None,
                [Some(green), Some(green)],
                [GREEN, GREEN],
                MATERIAL_UNIFORM_BYTES,
            ),
            (
                "instance_override",
                Some(Some(green)),
                Some(Some(blue)),
                [Some(blue), Some(green)],
                [BLUE, GREEN],
                MATERIAL_UNIFORM_BYTES,
            ),
            (
                "instance_explicit_none",
                Some(Some(green)),
                Some(None),
                [None, Some(green)],
                [WHITE, GREEN],
                MATERIAL_UNIFORM_BYTES,
            ),
            (
                "instance_inherit",
                Some(Some(green)),
                None,
                [Some(green), Some(green)],
                [GREEN, GREEN],
                0,
            ),
            (
                "definition_explicit_none",
                Some(None),
                None,
                [None, None],
                [WHITE, WHITE],
                MATERIAL_UNIFORM_BYTES,
            ),
            (
                "definition_inherit",
                None,
                None,
                [Some(red), Some(red)],
                [RED, RED],
                MATERIAL_UNIFORM_BYTES,
            ),
        ];
        let mut previous: Option<Observation> = None;
        for (index, (phase, definition, instance, materials, colors, material_upload)) in
            phases.into_iter().enumerate()
        {
            fixture.set_definition(definition);
            fixture.set_instance(0, instance);
            let current = observe(
                phase,
                &fixture,
                &ctx,
                &mut renderer,
                &mut view,
                &output,
                previous.as_ref(),
            )
            .await;
            assert_pixels(&current, colors);
            assert_eq!(
                [
                    fixture.material(&current.projection, 0),
                    fixture.material(&current.projection, 1)
                ],
                materials
            );
            if index == 0 {
                assert!(current.resources.geometry_bytes > 0);
                assert_eq!(
                    current.resources.geometry_upload_bytes,
                    current.resources.geometry_bytes
                );
                assert_eq!(current.resources.material_upload_bytes, material_upload);
                assert_eq!(
                    current.block_reads, 1,
                    "both instances decode one shared geometry block"
                );
            } else {
                assert_material_only(&current, material_upload);
                let prior = previous.as_ref().unwrap();
                assert_eq!(
                    current
                        .projection
                        .draws
                        .iter()
                        .map(|draw| &draw.geometry)
                        .collect::<Vec<_>>(),
                    prior
                        .projection
                        .draws
                        .iter()
                        .map(|draw| &draw.geometry)
                        .collect::<Vec<_>>()
                );
                assert_eq!(
                    current
                        .projection
                        .draws
                        .iter()
                        .map(|draw| &draw.id)
                        .collect::<Vec<_>>(),
                    prior
                        .projection
                        .draws
                        .iter()
                        .map(|draw| &draw.id)
                        .collect::<Vec<_>>()
                );
            }
            let material_count = if materials[0] == materials[1] { 1 } else { 2 };
            assert_eq!(current.resources.materials, material_count);
            assert_eq!(current.view.draw_calls, material_count);
            if (2..=4).contains(&index) {
                assert!(
                    current.changed[0] > 0,
                    "the edited instance must change visible pixels"
                );
                assert_eq!(
                    current.changed[1], 0,
                    "every pixel in the other instance's half-frame must remain unchanged"
                );
            }
            previous = Some(current);
        }
        validation(scope).await;
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn projected_three_state_bindings_isolate_pixels_and_share_geometry_native() {
        pollster::block_on(projected_three_state_bindings_isolate_pixels_and_share_geometry());
    }

    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
    async fn exact_material_pin_and_slot_reorder_preserve_projected_identity_and_pixels() {
        let ctx = context().await;
        let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
        let mut fixture = BindingFixture::new();
        fixture.set_definition(Some(Some(reference(fixture.green))));
        fixture.set_instance(0, Some(Some(reference(fixture.blue))));
        let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
        let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
        let output = target(&ctx);
        let pinned = observe(
            "pin_initial",
            &fixture,
            &ctx,
            &mut renderer,
            &mut view,
            &output,
            None,
        )
        .await;
        assert_pixels(&pinned, [BLUE, GREEN]);
        assert_eq!(pinned.resources.materials, 2);
        assert_eq!(
            pinned.resources.geometry_upload_bytes,
            pinned.resources.geometry_bytes
        );
        assert_eq!(
            pinned.resources.material_upload_bytes,
            2 * MATERIAL_UNIFORM_BYTES
        );
        assert_eq!(pinned.block_reads, 1);

        let yellow = fixture.advance_blue_head();
        assert_ne!(yellow.revision, fixture.blue.revision);
        let held = observe(
            "pin_ignores_new_head",
            &fixture,
            &ctx,
            &mut renderer,
            &mut view,
            &output,
            Some(&pinned),
        )
        .await;
        assert_eq!(held.projection, pinned.projection);
        assert_eq!(held.rgba, pinned.rgba);
        assert_material_only(&held, 0);

        let floating = AssetRef {
            asset: fixture.blue.asset,
            revision: None,
        };
        fixture.set_definition(Some(Some(floating)));
        let mixed = observe(
            "pinned_and_floating_versions",
            &fixture,
            &ctx,
            &mut renderer,
            &mut view,
            &output,
            Some(&held),
        )
        .await;
        assert_pixels(&mixed, [BLUE, YELLOW]);
        assert_eq!(
            fixture.material(&mixed.projection, 0),
            Some(reference(fixture.blue))
        );
        assert_eq!(fixture.material(&mixed.projection, 1), Some(floating));
        assert_eq!(
            mixed.resources.materials, 2,
            "two revisions of one Material Asset coexist"
        );
        assert_material_only(&mixed, MATERIAL_UNIFORM_BYTES);
        assert_eq!(
            mixed.changed[0], 0,
            "the exact pin must keep all of its pixels"
        );
        assert!(mixed.changed[1] > 0);

        let old_model = fixture.model;
        let old_document = fixture.source.models[&old_model].clone();
        fixture.reorder_model_slots();
        assert_eq!(fixture.model.asset, old_model.asset);
        assert_ne!(fixture.model.revision, old_model.revision);
        assert_eq!(
            fixture.source.models[&old_model], old_document,
            "old immutable Model remains intact"
        );
        let reordered = observe(
            "slot_reorder_new_model_revision",
            &fixture,
            &ctx,
            &mut renderer,
            &mut view,
            &output,
            Some(&mixed),
        )
        .await;
        assert_eq!(reordered.rgba, mixed.rgba);
        assert_eq!(reordered.changed, [0, 0]);
        assert_eq!(
            reordered
                .projection
                .draws
                .iter()
                .map(|draw| (&draw.id, draw.material, draw.world))
                .collect::<Vec<_>>(),
            mixed
                .projection
                .draws
                .iter()
                .map(|draw| (&draw.id, draw.material, draw.world))
                .collect::<Vec<_>>()
        );
        assert_eq!(
            reordered.resources.geometry_bytes,
            mixed.resources.geometry_bytes
        );
        assert_eq!(
            reordered.resources.geometry_upload_bytes, 0,
            "slot order changes do not change the immutable geometry representation"
        );
        assert_eq!(
            (
                reordered.resources.texture_upload_bytes,
                reordered.resources.material_upload_bytes
            ),
            (0, 0)
        );
        assert_eq!(
            reordered.block_reads, 0,
            "identical GPU geometry needs no source re-decode"
        );

        fixture.set_instance(0, None);
        let inherited = observe(
            "reordered_instance_inherit",
            &fixture,
            &ctx,
            &mut renderer,
            &mut view,
            &output,
            Some(&reordered),
        )
        .await;
        assert_pixels(&inherited, [YELLOW, YELLOW]);
        assert_material_only(&inherited, 0);
        assert_eq!(inherited.changed[1], 0);

        fixture.set_definition(None);
        let defaults = observe(
            "reordered_model_default",
            &fixture,
            &ctx,
            &mut renderer,
            &mut view,
            &output,
            Some(&inherited),
        )
        .await;
        assert_pixels(&defaults, [RED, RED]);
        assert_eq!(
            fixture.material(&defaults.projection, 0),
            Some(reference(fixture.red))
        );
        assert_eq!(
            fixture.material(&defaults.projection, 1),
            Some(reference(fixture.red))
        );
        assert_material_only(&defaults, MATERIAL_UNIFORM_BYTES);
        validation(scope).await;
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn exact_material_pin_and_slot_reorder_preserve_projected_identity_and_pixels_native() {
        pollster::block_on(
            exact_material_pin_and_slot_reorder_preserve_projected_identity_and_pixels(),
        );
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn six_orthographic_views_render_matching_grid_planes() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
    let a = target(&ctx);
    let b = target(&ctx);
    let size = math::Vec2::new(WIDTH as f32, HEIGHT as f32);
    for standard in StandardView::ALL {
        let mut orbit = OrbitCamera::default();
        orbit.set_standard_view(standard);
        let camera = orbit.camera_with_minimum_far(size, 250.).unwrap();
        let mut settings = StaticEnvironment::editor(size, orbit.distance());
        settings.spacing = 0.5;
        settings.plane = match standard {
            StandardView::Top | StandardView::Bottom => GridPlane::Xz,
            StandardView::Front | StandardView::Back => GridPlane::Xy,
            _ => GridPlane::Yz,
        };
        let mut sky = settings;
        sky.grid = false;
        let mut commands = encoder(&ctx);
        renderer
            .encode_with_environment(&mut view, &mut commands, &a, camera, [0.; 4], &settings)
            .unwrap();
        let grid = copy(&ctx, &mut commands, &a);
        renderer
            .encode_with_environment(&mut view, &mut commands, &b, camera, [0.; 4], &sky)
            .unwrap();
        let sky = copy(&ctx, &mut commands, &b);
        ctx.queue().submit(Some(commands.finish()));
        let grid = read(&ctx, grid).await;
        let sky = read(&ctx, sky).await;
        assert!(grid.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
        let differences = grid
            .as_chunks::<4>()
            .0
            .iter()
            .zip(sky.as_chunks::<4>().0.iter())
            .filter(|(a, b)| a != b)
            .count();
        assert!(
            differences > 200,
            "{standard:?} missing reference grid: {differences}"
        );
        // Parallel orthographic rays give a spatially constant sky in each standard view.
        assert_eq!(at(&sky, 2, 2), at(&sky, 60, 60));
    }
    validation(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn six_orthographic_views_render_matching_grid_planes_native() {
    pollster::block_on(six_orthographic_views_render_matching_grid_planes());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn editor_overlay_pixels_restore_resources_and_keep_encoder_order() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let fixture = Fixture::new(1);
    let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    let resource_stats = renderer.stats();
    let source_reads = fixture.source.reads.get();
    let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
    let a = target(&ctx);
    let b = target(&ctx);
    let mut environment = StaticEnvironment::editor(math::Vec2::new(64., 64.), 5.);
    environment.sky = false;
    environment.grid = false;
    let transforms = BTreeMap::from([(
        fixture.projection.draws[0].id.clone(),
        world([1.; 3], [3., 0., 0.5]),
    )]);
    let empty = BTreeMap::new();
    let mesh = |color| GizmoMesh {
        vertices: [[16., 16.], [48., 16.], [32., 48.]]
            .map(|position| GizmoVertex { position, color })
            .to_vec(),
    };
    let green = mesh([0., 1., 0., 1.]);
    let blue = mesh([0., 0., 1., 1.]);
    let mut commands = encoder(&ctx);
    renderer
        .encode_with_editor_overlay(
            &mut view,
            &mut commands,
            render::three_d::StaticSceneFrame {
                target: &a,
                camera: camera(),
                clear: [0.; 4],
            },
            &environment,
            &StaticEditorOverlay {
                highlights: None,
                transforms: &transforms,
                gizmo: Some(&green),
            },
        )
        .unwrap();
    assert_eq!(
        (view.stats().gizmo_draw_calls, view.stats().gizmo_triangles),
        (1, 1)
    );
    assert_eq!(view.stats().gizmo_upload_bytes, 72);
    let first = copy(&ctx, &mut commands, &a);
    // Same view/buffer, a later upload, and an opaque model: gizmos still draw last.
    renderer
        .encode_with_editor_overlay(
            &mut view,
            &mut commands,
            render::three_d::StaticSceneFrame {
                target: &b,
                camera: camera(),
                clear: [0.; 4],
            },
            &environment,
            &StaticEditorOverlay {
                highlights: None,
                transforms: &empty,
                gizmo: Some(&blue),
            },
        )
        .unwrap();
    let second = copy(&ctx, &mut commands, &b);
    ctx.queue().submit(Some(commands.finish()));
    near(at(&read(&ctx, first).await, 32, 32), [0, 255, 0, 255]);
    let prior = read(&ctx, second).await;
    near(at(&prior, 32, 32), [0, 0, 255, 255]);
    let stats = view.stats();
    for case in 0..4 {
        let mut invalid_transforms = transforms.clone();
        let mut invalid_mesh = green.clone();
        match case {
            0 => invalid_transforms
                .keys()
                .next()
                .cloned()
                .map(|key| {
                    let value = invalid_transforms.remove(&key).unwrap();
                    let mut wrong = key;
                    wrong.node = local("unknown-draw");
                    invalid_transforms.insert(wrong, value);
                })
                .unwrap(),
            1 => invalid_transforms
                .values_mut()
                .for_each(|value| *value = world([f64::NAN, 1., 1.], [0.; 3])),
            2 => invalid_mesh.vertices[0].position[0] = f32::INFINITY,
            _ => invalid_mesh.vertices.push(invalid_mesh.vertices[0]),
        }
        let mut commands = encoder(&ctx);
        assert!(
            renderer
                .encode_with_editor_overlay(
                    &mut view,
                    &mut commands,
                    render::three_d::StaticSceneFrame {
                        target: &b,
                        camera: camera(),
                        clear: [0.; 4]
                    },
                    &environment,
                    &StaticEditorOverlay {
                        highlights: None,
                        transforms: &invalid_transforms,
                        gizmo: Some(&invalid_mesh)
                    }
                )
                .is_err()
        );
        assert_eq!(view.stats(), stats);
        let after = copy(&ctx, &mut commands, &b);
        ctx.queue().submit(Some(commands.finish()));
        assert_eq!(
            read(&ctx, after).await,
            prior,
            "invalid overlay case {case} changed the target"
        );
    }
    let restored = pixels(&ctx, &renderer, &mut view, &b, camera()).await;
    near(at(&restored, 32, 32), [255, 0, 0, 255]);
    assert_eq!(view.stats().gizmo_draw_calls, 0);
    assert_eq!(view.stats().gizmo_upload_bytes, 0);
    assert_eq!(
        view.stats().gizmo_bytes,
        72,
        "capacity stays reusable until release"
    );
    assert_eq!(renderer.stats(), resource_stats);
    assert_eq!(fixture.source.reads.get(), source_reads);
    view.release_targets();
    assert_eq!(view.stats().gizmo_bytes, 0);
    validation(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn editor_overlay_pixels_restore_resources_and_keep_encoder_order_native() {
    pollster::block_on(editor_overlay_pixels_restore_resources_and_keep_encoder_order());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn editor_transform_overrides_update_mirror_and_transparent_order() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut fixture = Fixture::new(2);
    let red = fixture.add_material(unlit([1., 0., 0., 0.5], AlphaMode::Blend));
    let blue = fixture.add_material(unlit([0., 0., 1., 0.5], AlphaMode::Blend));
    fixture.projection.draws[0].material = Some(reference(red));
    fixture.projection.draws[0].world = world([1.; 3], [0., 0., 0.2]);
    fixture.projection.draws[1].material = Some(reference(blue));
    fixture.projection.draws[1].world = world([1.; 3], [0., 0., 0.4]);
    let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
    let output = target(&ctx);
    let before = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    near(at(&before, 32, 32), [188, 0, 137, 191]);
    let mut environment = StaticEnvironment::editor(math::Vec2::new(64., 64.), 5.);
    environment.sky = false;
    environment.grid = false;
    // Move red behind blue while mirroring it. A stale sort or stale winding loses this result.
    let transforms = BTreeMap::from([(
        fixture.projection.draws[0].id.clone(),
        world([-1., 1., 1.], [0., 0., 0.8]),
    )]);
    let mut commands = encoder(&ctx);
    renderer
        .encode_with_editor_overlay(
            &mut view,
            &mut commands,
            render::three_d::StaticSceneFrame {
                target: &output,
                camera: camera(),
                clear: [0.; 4],
            },
            &environment,
            &StaticEditorOverlay {
                highlights: None,
                transforms: &transforms,
                gizmo: None,
            },
        )
        .unwrap();
    let buffer = copy(&ctx, &mut commands, &output);
    ctx.queue().submit(Some(commands.finish()));
    near(at(&read(&ctx, buffer).await, 32, 32), [137, 0, 188, 191]);
    assert_eq!(
        pixels(&ctx, &renderer, &mut view, &output, camera()).await,
        before
    );
    validation(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn editor_transform_overrides_update_mirror_and_transparent_order_native() {
    pollster::block_on(editor_transform_overrides_update_mirror_and_transparent_order());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn silhouette_hover_and_selection_follow_geometry_and_restore() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut fixture = Fixture::new(1);
    let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    let resource_stats = renderer.stats();
    let reads = fixture.source.reads.get();
    let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
    let target = target(&ctx);
    let baseline = pixels(&ctx, &renderer, &mut view, &target, camera()).await;
    let mut environment = StaticEnvironment::editor(math::Vec2::new(64., 64.), 5.);
    environment.grid = false;
    environment.sky = false;
    let empty = BTreeMap::new();
    let transforms = BTreeMap::new();
    let selected = BTreeMap::from([(
        fixture.projection.draws[0].id.clone(),
        SceneHighlight::Selected,
    )]);
    let hovered = BTreeMap::from([(
        fixture.projection.draws[0].id.clone(),
        SceneHighlight::Hovered,
    )]);
    // Same view, same encoder: copied uniform/mask operations must retain chronological results.
    let mut commands = encoder(&ctx);
    let mut captures = Vec::new();
    for highlights in [&selected, &hovered, &empty] {
        renderer
            .encode_with_editor_overlay(
                &mut view,
                &mut commands,
                render::three_d::StaticSceneFrame {
                    target: &target,
                    camera: camera(),
                    clear: [0.; 4],
                },
                &environment,
                &StaticEditorOverlay {
                    highlights: Some(highlights),
                    transforms: &transforms,
                    gizmo: None,
                },
            )
            .unwrap();
        captures.push(copy(&ctx, &mut commands, &target));
    }
    ctx.queue().submit(Some(commands.finish()));
    let mut results = Vec::new();
    for capture in captures {
        results.push(read(&ctx, capture).await);
    }
    let (selection, hover) = (&results[0], &results[1]);
    assert_eq!(
        results[2], baseline,
        "no highlight restores original surface pixels"
    );
    near(at(selection, 32, 32), [255, 0, 0, 255]); // Interior preserves the red material.
    near(at(selection, 7, 7), [0; 4]); // Empty bounding-box corner is never outlined.
    assert!(
        at(selection, 17, 32)[0] > 150,
        "actual triangle sloping edge must glow: {:?}",
        at(selection, 17, 32)
    );
    assert!(
        at(selection, 14, 32)[3] > at(hover, 14, 32)[3],
        "only selection has a soft outer glow"
    );
    assert!(
        at(hover, 18, 32)[2] > 100,
        "hover follows the same sloping silhouette"
    );
    assert_eq!(renderer.stats(), resource_stats);
    assert_eq!(fixture.source.reads.get(), reads);
    #[cfg(not(target_arch = "wasm32"))]
    for (name, rgba) in [("selected", selection), ("hover", hover)] {
        image::save_buffer(
            format!("/tmp/cell-outline-{name}.png"),
            rgba,
            WIDTH,
            HEIGHT,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    // A complete nearer opaque occluder hides the selected mask, not just its surface.
    let mut occluder = fixture.projection.draws[0].clone();
    occluder.id.component = ProjectedComponentId::Author(fixture.ids.generate());
    occluder.world = world([1.2, 1.2, 1.], [0., 0., 0.25]);
    fixture.projection.draws.push(occluder);
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    let without = pixels(&ctx, &renderer, &mut view, &target, camera()).await;
    let mut commands = encoder(&ctx);
    renderer
        .encode_with_editor_overlay(
            &mut view,
            &mut commands,
            render::three_d::StaticSceneFrame {
                target: &target,
                camera: camera(),
                clear: [0.; 4],
            },
            &environment,
            &StaticEditorOverlay {
                highlights: Some(&selected),
                transforms: &transforms,
                gizmo: None,
            },
        )
        .unwrap();
    let capture = copy(&ctx, &mut commands, &target);
    ctx.queue().submit(Some(commands.finish()));
    assert_eq!(
        read(&ctx, capture).await,
        without,
        "occluded object must not acquire an x-ray rectangle"
    );
    // Alpha Mask discard must also remove the highlight; a transparent cutout has no edge.
    fixture.projection.draws.pop();
    // Material descriptions are immutable per revision; allocate a new identity for this change.
    let mask_material = fixture.add_material({
        let mut m = unlit([1., 0., 0., 0.], AlphaMode::Mask { cutoff: 0.5 });
        m.double_sided = true;
        m
    });
    fixture.projection.draws[0].material = Some(reference(mask_material));
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    let mut commands = encoder(&ctx);
    renderer
        .encode_with_editor_overlay(
            &mut view,
            &mut commands,
            render::three_d::StaticSceneFrame {
                target: &target,
                camera: camera(),
                clear: [0.; 4],
            },
            &environment,
            &StaticEditorOverlay {
                highlights: Some(&selected),
                transforms: &transforms,
                gizmo: None,
            },
        )
        .unwrap();
    let capture = copy(&ctx, &mut commands, &target);
    ctx.queue().submit(Some(commands.finish()));
    assert!(
        read(&ctx, capture).await.iter().all(|v| *v == 0),
        "alpha-discarded pixels cannot glow"
    );
    // Invalid stale identity must leave the accepted view untouched.
    let prior_stats = view.stats();
    let mut stale = fixture.projection.draws[0].id.clone();
    stale.component = ProjectedComponentId::Author(fixture.ids.generate());
    let stale = BTreeMap::from([(stale, SceneHighlight::Selected)]);
    let mut commands = encoder(&ctx);
    assert!(
        renderer
            .encode_with_editor_overlay(
                &mut view,
                &mut commands,
                render::three_d::StaticSceneFrame {
                    target: &target,
                    camera: camera(),
                    clear: [0.; 4]
                },
                &environment,
                &StaticEditorOverlay {
                    highlights: Some(&stale),
                    transforms: &transforms,
                    gizmo: None
                }
            )
            .is_err()
    );
    assert_eq!(view.stats(), prior_stats);
    view.release_targets();
    assert_eq!(view.stats().highlight_bytes, 0);
    validation(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn silhouette_hover_and_selection_follow_geometry_and_restore_native() {
    pollster::block_on(silhouette_hover_and_selection_follow_geometry_and_restore());
}

/// Fixed-device baseline: two independent renderers plus a repeated update. This probe deliberately
/// reports duplication rather than asserting that duplicated allocations must remain the design.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn resource_preparation_metrics_native() {
    pollster::block_on(async {
        let ctx = context().await;
        let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
        let fixture = Fixture::new(2);
        let mut first = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
        let mut second = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
        first.update(&fixture.projection, &fixture.source).unwrap();
        let cold = first.stats();
        assert!(cold.geometry_decode_bytes > 0 && cold.texture_decode_bytes > 0);
        first.update(&fixture.projection, &fixture.source).unwrap();
        let warm = first.stats();
        assert_eq!(warm.geometry_decode_bytes + warm.texture_decode_bytes, 0);
        assert_eq!(warm.geometry_upload_bytes + warm.texture_upload_bytes, 0);
        assert_eq!(warm.geometry_cache_hits, cold.geometries);
        assert_eq!(warm.texture_cache_hits, cold.textures);
        second.update(&fixture.projection, &fixture.source).unwrap();
        eprintln!(
            "RESOURCE_PREPARATION_BASELINE cold={cold:?} warm={warm:?} second={:?}",
            second.stats()
        );
        let mut a = StaticSceneView::new(&first, StaticViewLimits::default());
        let mut b = StaticSceneView::new(&second, StaticViewLimits::default());
        let output = target(&ctx);
        assert_eq!(
            pixels(&ctx, &first, &mut a, &output, camera()).await,
            pixels(&ctx, &second, &mut b, &output, camera()).await
        );
        validation(scope).await;
    });
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn matcap_is_view_space_without_mesh_uv_or_double_sampling() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut fixture = Fixture::new(1);
    let (mut model, mut bytes) = triangle();
    let normal = append(
        &mut bytes,
        ElementFormat::F32x3,
        [0.6_f32, 0.8, 0.]
            .repeat(3)
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect(),
    );
    let primitive = &mut model.meshes[0].primitives[0];
    primitive.normals = Some(normal);
    primitive.texcoords.clear();
    model.blocks[0].blob = BlobId::for_bytes(&bytes);
    model.blocks[0].len = bytes.len() as u64;
    model.validate().unwrap();
    fixture.source.blocks.insert(model.blocks[0].blob, bytes);
    fixture.source.models.insert(fixture.model, model);
    // Top-left red, top-right green, bottom-left blue, bottom-right yellow.
    let rgba = [
        255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 0, 255,
    ];
    let tex = texture(rgba);
    fixture
        .source
        .blocks
        .insert(tex.blocks[0].blob, rgba.to_vec());
    fixture.source.textures.insert(fixture.texture, tex);
    let mut binding = binding(fixture.texture);
    binding.usage = TextureUsage::MatCap;
    binding.channels = TextureChannels::Rgb;
    let material = fixture.add_material(MaterialAsset {
        model: MaterialModel::MatCap {
            tint: [0.5, 0.5, 0.5, 1.],
        },
        alpha: AlphaMode::Opaque,
        double_sided: true,
        textures: vec![binding],
    });
    fixture.projection.draws[0].material = Some(reference(material));
    let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    let output = target(&ctx);
    let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
    let front = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    near(at(&front, 32, 32), [0, 188, 0, 255]);
    let mut rolled = camera();
    rolled.view_projection[0] = [0., -1., 0., 0.];
    rolled.view_projection[1] = [1., 0., 0., 0.];
    let turned = pixels(&ctx, &renderer, &mut view, &output, rolled).await;
    near(at(&turned, 32, 32), [188, 188, 0, 255]);
    let mut shifted = fixture.source.materials[&material].clone();
    shifted.textures[0].transform.offset = [-0.5, 0.];
    let shifted = fixture.add_material(shifted);
    fixture.projection.draws[0].material = Some(reference(shifted));
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    let transformed = pixels(&ctx, &renderer, &mut view, &output, rolled).await;
    near(at(&transformed, 32, 32), [0, 0, 188, 255]);
    validation(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn matcap_is_view_space_without_mesh_uv_or_double_sampling_native() {
    pollster::block_on(matcap_is_view_space_without_mesh_uv_or_double_sampling());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn dynamic_skin_palettes_reuse_budget_and_retire() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut fixture = Fixture::new(2);
    let (model, bytes, translated) = skinned_triangle();
    fixture
        .source
        .blocks
        .insert(BlobId::for_bytes(&bytes), bytes);
    fixture.source.models.insert(fixture.model, model);
    let identity = [
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [0., 0., 0., 1.],
    ];
    for draw in &mut fixture.projection.draws {
        draw.skin_palette = Some(vec![identity, translated]);
    }
    let same = fixture.projection.clone();
    let bytes = cell_3d::skinning::MAX_JOINTS as u64 * 64;
    let mut renderer = StaticSceneRenderer::new(
        &ctx,
        StaticSceneLimits {
            max_skin_palette_bytes: bytes * 2,
            ..Default::default()
        },
    );
    renderer.update(&same, &fixture.source).unwrap();
    assert_eq!(renderer.stats().skin_palette_allocations, 1);
    assert_eq!(renderer.stats().skin_palette_bytes, bytes);
    renderer.update(&same, &fixture.source).unwrap();
    assert_eq!(renderer.stats().skin_palette_allocations, 0);
    assert_eq!(renderer.stats().skin_palette_upload_bytes, 0);
    let output = target(&ctx);
    let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
    let before = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    fixture.projection.draws[1].skin_palette.as_mut().unwrap()[1][3][0] = -0.5;
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    assert_eq!(renderer.stats().skin_palette_bytes, bytes * 2);
    assert_eq!(renderer.stats().skin_palette_allocations, 1);
    let changed = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    assert_ne!(changed, before);
    near(at(&changed, 20, 32), [255, 0, 0, 255]);
    near(at(&changed, 40, 32), [255, 0, 0, 255]);
    renderer.update(&same, &fixture.source).unwrap();
    assert_eq!(renderer.stats().skin_palette_bytes, bytes);
    assert_eq!(renderer.stats().skin_palette_allocations, 0);
    assert_eq!(
        pixels(&ctx, &renderer, &mut view, &output, camera()).await,
        before
    );
    let mut limited = StaticSceneRenderer::new(
        &ctx,
        StaticSceneLimits {
            max_skin_palette_bytes: bytes,
            ..Default::default()
        },
    );
    limited.update(&same, &fixture.source).unwrap();
    let accepted = limited.stats();
    assert!(matches!(
        limited.update(&fixture.projection, &fixture.source),
        Err(StaticRenderError::Budget("skin palette bytes"))
    ));
    assert_eq!(limited.stats(), accepted);
    let mut limited_view = StaticSceneView::new(&limited, StaticViewLimits::default());
    assert_eq!(
        pixels(&ctx, &limited, &mut limited_view, &output, camera()).await,
        before
    );
    validation(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn dynamic_skin_palettes_reuse_budget_and_retire_native() {
    pollster::block_on(dynamic_skin_palettes_reuse_budget_and_retire());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn flat_color_overrides_rgb_but_preserves_alpha_coverage() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut fixture = Fixture::new(1);
    let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
    let output = target(&ctx);
    for alpha in [
        AlphaMode::Opaque,
        AlphaMode::Mask { cutoff: 0.5 },
        AlphaMode::Blend,
    ] {
        let tex = fixture.replace_texture([255, 0, 0, 64].repeat(4).try_into().unwrap());
        let mut material = unlit([0., 1., 0., 1.], alpha.clone());
        material.textures.push(binding(tex));
        let key = fixture.add_material(material);
        fixture.projection.draws[0].material = Some(reference(key));
        renderer
            .update(&fixture.projection, &fixture.source)
            .unwrap();
        view.set_shading(ShadingSettings::default());
        let old = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
        let plan = ResolvedRenderPlan::resolve(
            cell_3d::display::DisplayRequest::preset(
                cell_3d::display::DisplayPreset::EditFast,
                cell_3d::display::ViewPurpose::SceneEdit,
            ),
            Default::default(),
            Default::default(),
        )
        .unwrap();
        plan.apply_to_view(&renderer, &mut view).unwrap();
        // Exposure and tone mapping must not alter FlatColor, even through the legacy setter.
        view.set_shading(ShadingSettings {
            mode: ShadingMode::FlatColor,
            exposure: 10.,
            tone_mapping: true,
        });
        let flat = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
        match alpha {
            AlphaMode::Opaque => {
                near(at(&old, 32, 32), [0, 0, 0, 255]);
                near(at(&flat, 32, 32), [0, 255, 0, 255]);
            }
            AlphaMode::Mask { .. } => near(at(&flat, 32, 32), [0; 4]),
            AlphaMode::Blend => near(at(&flat, 32, 32), [0, 137, 0, 64]),
        }
    }
    // MatCap declares RGB, so its stored alpha must never cut holes in the material.
    let tex = fixture.replace_texture([255, 0, 0, 0].repeat(4).try_into().unwrap());
    let mut matcap = binding(tex);
    matcap.usage = TextureUsage::MatCap;
    matcap.channels = TextureChannels::Rgb;
    let key = fixture.add_material(MaterialAsset {
        model: MaterialModel::MatCap {
            tint: [0.5, 0.5, 0.5, 1.],
        },
        alpha: AlphaMode::Mask { cutoff: 0.5 },
        double_sided: true,
        textures: vec![matcap],
    });
    fixture.projection.draws[0].material = Some(reference(key));
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    view.set_shading(ShadingSettings::default());
    near(
        at(
            &pixels(&ctx, &renderer, &mut view, &output, camera()).await,
            32,
            32,
        ),
        [188, 0, 0, 255],
    );
    view.set_shading(ShadingSettings {
        mode: ShadingMode::FlatColor,
        ..Default::default()
    });
    near(
        at(
            &pixels(&ctx, &renderer, &mut view, &output, camera()).await,
            32,
            32,
        ),
        [188, 188, 188, 255],
    );
    validation(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn flat_color_overrides_rgb_but_preserves_alpha_coverage_native() {
    pollster::block_on(flat_color_overrides_rgb_but_preserves_alpha_coverage());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn resource_demand_switches_prepare_only_required_maps_and_reuse_geometry() {
    use cell_3d::display::ResourceDemand;
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut fixture = Fixture::pbr_with_five_maps(AlphaMode::Opaque, 255);
    let full_blocks = fixture.source.blocks.clone();
    fixture.source.demand = ResourceDemand::FLAT;
    fixture.omit_texture_payloads_except(None);
    let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    let flat_stats = renderer.stats();
    assert_eq!(flat_stats.textures, 0);
    assert_eq!(flat_stats.texture_bytes, 0);
    assert_eq!(flat_stats.texture_decode_bytes, 0);
    assert_eq!(flat_stats.texture_upload_bytes, 0);
    assert!(flat_stats.geometry_upload_bytes > 0);
    let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
    view.set_shading(ShadingSettings {
        mode: ShadingMode::FlatColor,
        ..Default::default()
    });
    let output = target(&ctx);
    let flat = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    near(at(&flat, 32, 32), [0, 255, 0, 255]);

    fixture.source.demand = ResourceDemand::FULL;
    fixture.source.blocks = full_blocks;
    let reads_before = fixture.source.reads.get();
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    let full_stats = renderer.stats();
    assert_eq!(full_stats.geometries, 1);
    assert_eq!(full_stats.geometry_decode_bytes, 0);
    assert_eq!(full_stats.geometry_upload_bytes, 0);
    assert_eq!(full_stats.geometry_cache_hits, 1);
    assert_eq!(full_stats.textures, 5);
    assert_eq!(full_stats.texture_bytes, 5 * 16);
    assert_eq!(full_stats.texture_decode_bytes, 5 * 16);
    assert_eq!(full_stats.texture_upload_bytes, 5 * 16);
    assert_eq!(fixture.source.reads.get() - reads_before, 5);
    view.set_shading(ShadingSettings {
        mode: ShadingMode::MaterialPreview,
        ..Default::default()
    });
    let lit = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    assert_eq!(at(&lit, 32, 32)[3], 255);
    assert_ne!(at(&lit, 32, 32), at(&flat, 32, 32));

    fixture.source.demand = ResourceDemand::FLAT;
    fixture.omit_texture_payloads_except(None);
    let reads_before = fixture.source.reads.get();
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    let returned = renderer.stats();
    assert_eq!(returned.geometry_upload_bytes, 0);
    assert_eq!(returned.geometry_decode_bytes, 0);
    assert_eq!(returned.geometry_bytes, flat_stats.geometry_bytes);
    assert_eq!(returned.textures, 0);
    assert_eq!(returned.texture_bytes, 0);
    assert_eq!(returned.texture_decode_bytes, 0);
    assert_eq!(returned.texture_upload_bytes, 0);
    assert_eq!(fixture.source.reads.get(), reads_before);
    view.set_shading(ShadingSettings {
        mode: ShadingMode::FlatColor,
        ..Default::default()
    });
    assert_eq!(
        pixels(&ctx, &renderer, &mut view, &output, camera()).await,
        flat,
        "returning to Flat must also replace the Full material binding"
    );
    validation(scope).await;
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn resource_demand_switches_prepare_only_required_maps_and_reuse_geometry_native() {
    pollster::block_on(resource_demand_switches_prepare_only_required_maps_and_reuse_geometry());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn flat_resource_demand_keeps_only_mask_and_blend_base_alpha_payloads() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    for (alpha, expected) in [
        (AlphaMode::Mask { cutoff: 0.5 }, [0; 4]),
        (AlphaMode::Blend, [0, 137, 0, 64]),
    ]
    .into_iter()
    {
        let mut fixture = Fixture::pbr_with_five_maps(alpha, 64);
        fixture.source.demand = cell_3d::display::ResourceDemand::FLAT;
        fixture.omit_texture_payloads_except(Some(TextureUsage::BaseColor));
        let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
        renderer
            .update(&fixture.projection, &fixture.source)
            .unwrap();
        let stats = renderer.stats();
        assert_eq!(stats.textures, 1);
        assert_eq!(stats.texture_bytes, 16);
        // Closing the first renderer may reclaim its unused pool entries.
        assert_eq!(stats.texture_decode_bytes, 16);
        assert_eq!(stats.texture_upload_bytes, 16);
        let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
        view.set_shading(ShadingSettings {
            mode: ShadingMode::FlatColor,
            ..Default::default()
        });
        near(
            at(
                &pixels(&ctx, &renderer, &mut view, &target(&ctx), camera()).await,
                32,
                32,
            ),
            expected,
        );
    }
    validation(scope).await;
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn flat_resource_demand_keeps_only_mask_and_blend_base_alpha_payloads_native() {
    pollster::block_on(flat_resource_demand_keeps_only_mask_and_blend_base_alpha_payloads());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn unprepared_lit_view_rejects_without_mutating_pixels_or_accepted_stats() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut fixture = Fixture::pbr_with_five_maps(AlphaMode::Opaque, 255);
    fixture.source.demand = cell_3d::display::ResourceDemand::FLAT;
    fixture.omit_texture_payloads_except(None);
    let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
    view.set_shading(ShadingSettings {
        mode: ShadingMode::FlatColor,
        ..Default::default()
    });
    let output = target(&ctx);
    let prior = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    let scene_stats = renderer.stats();
    let view_stats = view.stats();
    for mode in [ShadingMode::Scene, ShadingMode::MaterialPreview] {
        view.set_shading(ShadingSettings {
            mode,
            ..Default::default()
        });
        let mut commands = encoder(&ctx);
        let error = renderer
            .encode(&mut view, &mut commands, &output, camera(), [1.; 4])
            .unwrap_err();
        assert!(matches!(error, StaticRenderError::Missing(_)), "{error}");
        assert_eq!(renderer.stats(), scene_stats);
        assert_eq!(view.stats(), view_stats);
        let readback = copy(&ctx, &mut commands, &output);
        ctx.queue().submit(Some(commands.finish()));
        assert_eq!(read(&ctx, readback).await, prior);
    }
    validation(scope).await;
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn unprepared_lit_view_rejects_without_mutating_pixels_or_accepted_stats_native() {
    pollster::block_on(unprepared_lit_view_rejects_without_mutating_pixels_or_accepted_stats());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn omitted_visual_payloads_still_validate_every_declared_material_uv_set() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut fixture = Fixture::pbr_with_five_maps(AlphaMode::Opaque, 255);
    fixture.source.demand = cell_3d::display::ResourceDemand::FLAT;
    fixture.omit_texture_payloads_except(None);
    let material = fixture.source.materials[&fixture.material].clone();
    let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
    view.set_shading(ShadingSettings {
        mode: ShadingMode::FlatColor,
        ..Default::default()
    });
    let output = target(&ctx);
    let prior = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    let stats = renderer.stats();
    for index in 0..material.textures.len() {
        let mut invalid = material.clone();
        // This is a valid material declaration, but the fixture only supplies UV0 and UV1.
        invalid.textures[index].uv_set = 3;
        invalid.validate().unwrap();
        let key = fixture.add_material(invalid);
        fixture.projection.draws[0].material = Some(reference(key));
        let error = renderer
            .update(&fixture.projection, &fixture.source)
            .unwrap_err();
        assert!(
            matches!(
                error,
                StaticRenderError::Missing("material UV set in primitive")
            ),
            "omitted {:?} binding bypassed geometry validation: {error}",
            material.textures[index].usage
        );
        assert_eq!(renderer.stats(), stats);
        assert_eq!(
            pixels(&ctx, &renderer, &mut view, &output, camera()).await,
            prior
        );
    }
    validation(scope).await;
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn omitted_visual_payloads_still_validate_every_declared_material_uv_set_native() {
    pollster::block_on(omitted_visual_payloads_still_validate_every_declared_material_uv_set());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn verified_cpu_payloads_are_reused_by_two_independent_gpu_renderers() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut fixture = Fixture::new(1);
    let (geometry, mips) = fixture.verified_inputs();
    fixture.source.verified_primitives.insert(
        fixture.projection.draws[0]
            .geometry
            .model()
            .unwrap()
            .clone(),
        geometry,
    );
    fixture.source.verified_mips.insert(fixture.texture, mips);
    // A fallback decode cannot accidentally make the shared-input test pass.
    fixture.source.blocks.clear();
    let mut first = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    let mut second = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    let mut observations = Vec::new();
    for (index, renderer) in [&mut first, &mut second].into_iter().enumerate() {
        renderer
            .update(&fixture.projection, &fixture.source)
            .unwrap();
        let stats = renderer.stats();
        assert_eq!(stats.geometry_decode_bytes, 0);
        assert_eq!(stats.texture_decode_bytes, 0);
        if index == 0 {
            assert_eq!(stats.geometry_cpu_cache_hits, 1);
            assert_eq!(stats.texture_cpu_cache_hits, 1);
            assert!(stats.geometry_upload_bytes > 0);
            assert_eq!(stats.texture_upload_bytes, 16);
            assert!(stats.material_upload_bytes > 0);
        } else {
            assert_eq!(stats.geometry_upload_bytes + stats.texture_upload_bytes, 0);
            assert_eq!(stats.material_upload_bytes, 0);
            assert_eq!(stats.shared_geometry_hits, 1);
            assert_eq!(stats.shared_texture_hits, 1);
            assert!(stats.shared_material_hits > 0);
        }
        let mut view = StaticSceneView::new(renderer, StaticViewLimits::default());
        let output = target(&ctx);
        let raster = pixels(&ctx, renderer, &mut view, &output, camera()).await;
        near(at(&raster, 32, 32), [255, 0, 0, 255]);
        observations.push((stats, raster));
    }
    assert_eq!(fixture.source.reads.get(), 0);
    assert_eq!(observations[0].1, observations[1].1);
    assert!(observations[0].0.geometry_upload_bytes > 0);
    assert_eq!(observations[1].0.geometry_upload_bytes, 0);
    assert_eq!(
        observations[0].0.texture_bytes,
        observations[1].0.texture_bytes
    );
    let budget = ctx.device_resources().budget();
    let charged = budget.stats();
    assert_eq!(
        charged.by_class[&ResourceClass::Geometry],
        observations[0].0.geometry_bytes
    );
    assert_eq!(
        charged.by_class[&ResourceClass::Texture],
        observations[0].0.texture_bytes
    );
    assert_eq!(
        charged.by_class[&ResourceClass::Material],
        observations[0].0.material_upload_bytes + observations[1].0.material_upload_bytes
    );
    // Pipelines, default white, skin and view targets are outside this stage's ledger coverage.
    drop(first);
    let remaining = budget.stats();
    assert_eq!(
        remaining.by_class[&ResourceClass::Material],
        charged.by_class[&ResourceClass::Material]
    );
    assert_eq!(
        remaining.by_class[&ResourceClass::Geometry],
        observations[1].0.geometry_bytes
    );
    assert_eq!(
        remaining.by_class[&ResourceClass::Texture],
        observations[1].0.texture_bytes
    );
    assert!(
        remaining.by_class[&ResourceClass::Material] >= observations[1].0.material_upload_bytes
    );
    assert!(
        remaining.by_class[&ResourceClass::Material] <= charged.by_class[&ResourceClass::Material]
    );
    let mut view = StaticSceneView::new(&second, StaticViewLimits::default());
    assert_eq!(
        pixels(&ctx, &second, &mut view, &target(&ctx), camera()).await,
        observations[1].1
    );
    validation(scope).await;
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn verified_cpu_payloads_are_reused_by_two_independent_gpu_renderers_native() {
    pollster::block_on(verified_cpu_payloads_are_reused_by_two_independent_gpu_renderers());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn mismatched_verified_payloads_reject_without_replacing_accepted_gpu_state() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut fixture = Fixture::new(1);
    let (geometry, mips) = fixture.verified_inputs();
    let original_model = fixture.source.models[&fixture.model].clone();
    let mut alternate_bytes = fixture.source.blocks[&original_model.blocks[0].blob].clone();
    alternate_bytes[..4].copy_from_slice(&(-0.25_f32).to_le_bytes());
    let mut alternate_model = original_model.clone();
    alternate_model.blocks[0].blob = BlobId::for_bytes(&alternate_bytes);
    let alternate_geometry = Arc::new(
        alternate_model
            .decode_verified_primitive(&local("primitive"), 1024 * 1024, |_| {
                Some(alternate_bytes.as_slice())
            })
            .unwrap(),
    );
    assert_ne!(alternate_geometry.fingerprint(), geometry.fingerprint());
    fixture.source.verified_primitives.insert(
        fixture.projection.draws[0]
            .geometry
            .model()
            .unwrap()
            .clone(),
        geometry.clone(),
    );
    fixture
        .source
        .verified_mips
        .insert(fixture.texture, mips.clone());
    fixture.source.blocks.clear();
    let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
    let output = target(&ctx);
    let prior = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    let stats = renderer.stats();

    for geometry_mismatch in [true, false] {
        let expected = if geometry_mismatch {
            // A changed descriptor produces a fresh physical key. A new canonical version
            // alone is intentionally insufficient now that identical GPU representations share.
            let model = version(&mut fixture.ids);
            fixture.source.models.insert(model, alternate_model.clone());
            fixture.projection.draws[0]
                .geometry
                .model_mut()
                .unwrap()
                .model = model;
            fixture.source.verified_primitives.insert(
                fixture.projection.draws[0]
                    .geometry
                    .model()
                    .unwrap()
                    .clone(),
                geometry.clone(),
            );
            "shared decoded primitive identity"
        } else {
            fixture.projection.draws[0]
                .geometry
                .model_mut()
                .unwrap()
                .model = fixture.model;
            let changed = fixture.replace_texture([0, 255, 0, 255].repeat(4).try_into().unwrap());
            assert_ne!(
                fixture.source.textures[&changed].mip_fingerprint().unwrap(),
                mips.fingerprint()
            );
            fixture.source.verified_mips.insert(changed, mips.clone());
            "shared decoded mip identity"
        };
        let view_stats = view.stats();
        let error = renderer
            .update(&fixture.projection, &fixture.source)
            .unwrap_err();
        assert!(
            matches!(error, StaticRenderError::Missing(message) if message == expected),
            "{error}"
        );
        assert_eq!(renderer.stats(), stats);
        assert_eq!(view.stats(), view_stats);
        assert_eq!(
            pixels(&ctx, &renderer, &mut view, &output, camera()).await,
            prior
        );
        assert_eq!(
            fixture.source.reads.get(),
            0,
            "mismatched verified values must not silently fall back"
        );
    }
    validation(scope).await;
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn mismatched_verified_payloads_reject_without_replacing_accepted_gpu_state_native() {
    pollster::block_on(mismatched_verified_payloads_reject_without_replacing_accepted_gpu_state());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn primitive_cpu_fingerprint_ignores_unrelated_floor_but_tracks_streams_and_blobs() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut fixture = Fixture::new(1);
    let (geometry, mips) = fixture.verified_inputs();
    let mut expanded = fixture.source.models[&fixture.model].clone();
    let original_bytes = fixture.source.blocks[&expanded.blocks[0].blob].clone();
    let mut floor_bytes = original_bytes.clone();
    floor_bytes[..4].copy_from_slice(&(-0.5_f32).to_le_bytes());
    let mut floor = expanded.meshes[0].primitives[0].clone();
    floor.id = local("unrelated-floor");
    for stream in [&mut floor.positions, &mut floor.indices]
        .into_iter()
        .chain(floor.texcoords.iter_mut())
    {
        for chunk in &mut stream.chunks {
            chunk.role = "floor-geometry".into();
        }
    }
    expanded.meshes[0].primitives.push(floor);
    expanded.blocks.push(DataBlock {
        role: "floor-geometry".into(),
        blob: BlobId::for_bytes(&floor_bytes),
        len: floor_bytes.len() as u64,
    });
    expanded.validate().unwrap();
    assert_eq!(
        expanded.primitive_fingerprint(&local("primitive")).unwrap(),
        geometry.fingerprint()
    );
    let expanded_version = version(&mut fixture.ids);
    fixture
        .source
        .models
        .insert(expanded_version, expanded.clone());
    fixture.projection.draws[0]
        .geometry
        .model_mut()
        .unwrap()
        .model = expanded_version;
    fixture.source.verified_primitives.insert(
        fixture.projection.draws[0]
            .geometry
            .model()
            .unwrap()
            .clone(),
        geometry.clone(),
    );
    fixture.source.verified_mips.insert(fixture.texture, mips);
    fixture.source.blocks.clear();
    let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    assert_eq!(renderer.stats().geometry_cpu_cache_hits, 1);
    assert_eq!(renderer.stats().geometry_decode_bytes, 0);
    let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
    let output = target(&ctx);
    let prior = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    near(at(&prior, 32, 32), [255, 0, 0, 255]);
    let stats = renderer.stats();

    for change_stream in [true, false] {
        let mut changed = expanded.clone();
        if change_stream {
            // Both streams remain individually valid, but UV0 now identifies different bytes.
            changed.meshes[0].primitives[0].texcoords.swap(0, 1);
        } else {
            let mut changed_bytes = original_bytes.clone();
            changed_bytes[..4].copy_from_slice(&(-0.25_f32).to_le_bytes());
            changed.blocks[0].blob = BlobId::for_bytes(&changed_bytes);
        }
        changed.validate().unwrap();
        assert_ne!(
            changed.primitive_fingerprint(&local("primitive")).unwrap(),
            geometry.fingerprint()
        );
        let changed_version = version(&mut fixture.ids);
        fixture.source.models.insert(changed_version, changed);
        fixture.projection.draws[0]
            .geometry
            .model_mut()
            .unwrap()
            .model = changed_version;
        fixture.source.verified_primitives.insert(
            fixture.projection.draws[0]
                .geometry
                .model()
                .unwrap()
                .clone(),
            geometry.clone(),
        );
        let error = renderer
            .update(&fixture.projection, &fixture.source)
            .unwrap_err();
        assert!(
            matches!(
                error,
                StaticRenderError::Missing("shared decoded primitive identity")
            ),
            "{error}"
        );
        assert_eq!(renderer.stats(), stats);
        assert_eq!(
            pixels(&ctx, &renderer, &mut view, &output, camera()).await,
            prior
        );
    }
    assert_eq!(fixture.source.reads.get(), 0);
    validation(scope).await;
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn primitive_cpu_fingerprint_ignores_unrelated_floor_but_tracks_streams_and_blobs_native() {
    pollster::block_on(
        primitive_cpu_fingerprint_ignores_unrelated_floor_but_tracks_streams_and_blobs(),
    );
}

/// Measure this fixture's tracked representation sizes through the real renderer, without
/// duplicating private vertex/material layout constants in budget tests. Complete its uploads
/// and draw before dropping the probe; the following tests control their own simulated pins.
async fn fixture_residency_cost(
    ctx: &RenderContext<'_>,
    fixture: &Fixture,
) -> (StaticSceneStats, u64, u64, u64) {
    let mut probe = StaticSceneRenderer::new(ctx, StaticSceneLimits::default());
    probe.update(&fixture.projection, &fixture.source).unwrap();
    let mut view = StaticSceneView::new(&probe, StaticViewLimits::default());
    let output = target(ctx);
    near(
        at(
            &pixels(ctx, &probe, &mut view, &output, camera()).await,
            32,
            32,
        ),
        [255, 0, 0, 255],
    );
    let stats = probe.stats();
    assert!(stats.material_upload_bytes > 0);
    (
        stats,
        probe.shared_auxiliary_stats().measurable_bytes,
        view.stats().hdr_bytes
            + view.stats().depth_bytes
            + output.estimated_bytes()
            + view.constant_buffer_bytes()
            + view.stats().instance_bytes
            + view.stats().gizmo_bytes,
        view.stats().dynamic_upload_bytes,
    )
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn scoped_scene_renderers_share_working_set_and_keep_inflight_cost_after_close() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut fixture = Fixture::new(1);
    let (cost, auxiliary, view_targets, frame_upload) =
        fixture_residency_cost(&ctx, &fixture).await;
    let shared = auxiliary + cost.geometry_bytes + cost.texture_bytes + view_targets;
    let material = cost.material_upload_bytes;
    // Both views share one immutable material binding. A replacement fits after
    // completion, but not while the old binding and frame upload remain pinned.
    let limits = ConsumerBudgetLimits {
        max_working_set_bytes: shared
            + material
            + frame_upload
            + (material + cost.texture_bytes) / 2,
        max_resources: 64,
    };
    assert!(shared + 2 * material + cost.texture_bytes <= limits.max_working_set_bytes);
    assert!(
        shared + 2 * material + cost.texture_bytes + frame_upload > limits.max_working_set_bytes
    );
    let resources = ctx.device_resources();
    let first_consumer = resources
        .scoped_consumer("gpu-test/same-scene", ConsumerKind::Scene, limits)
        .unwrap();
    let second_consumer = resources
        .scoped_consumer("gpu-test/same-scene", ConsumerKind::Scene, limits)
        .unwrap();
    assert_eq!(first_consumer.id(), second_consumer.id());
    let consumer = second_consumer.clone();
    let mut first =
        StaticSceneRenderer::with_consumer(&ctx, StaticSceneLimits::default(), first_consumer)
            .unwrap();
    let mut second =
        StaticSceneRenderer::with_consumer(&ctx, StaticSceneLimits::default(), second_consumer)
            .unwrap();
    first.update(&fixture.projection, &fixture.source).unwrap();
    second.update(&fixture.projection, &fixture.source).unwrap();
    assert_eq!(
        consumer.stats().working_set_bytes,
        shared - view_targets + material
    );
    let mut view = StaticSceneView::new(&second, StaticViewLimits::default());
    let output = target(&ctx);
    let (old_pixels, completion) =
        pixels_with_delayed_completion(&ctx, &second, &mut view, &output, Some(&first)).await;
    drop(first);
    assert_eq!(
        consumer.stats().working_set_bytes,
        shared + material + frame_upload
    );
    let reopened = resources
        .scoped_consumer("gpu-test/same-scene", ConsumerKind::Scene, limits)
        .unwrap();
    assert_eq!(reopened.id(), consumer.id());
    fixture.replace_texture([0, 255, 0, 255].repeat(4).try_into().unwrap());
    let before = second.stats();
    let pools_before = second.shared_pool_stats();
    let charge_before = resources.budget().stats().by_class;
    let error = second
        .update(&fixture.projection, &fixture.source)
        .unwrap_err();
    assert!(
        matches!(
            error,
            StaticRenderError::ResourceBudget(ResourceBudgetError::ConsumerBudgetExceeded)
        ),
        "{error}"
    );
    assert_eq!(second.stats(), before);
    assert_eq!(second.shared_pool_stats(), pools_before);
    let charge_after = resources.budget().stats().by_class;
    for class in [ResourceClass::Geometry, ResourceClass::Texture] {
        assert_eq!(charge_after[&class], charge_before[&class]);
    }
    assert!(charge_after[&ResourceClass::Material] <= charge_before[&ResourceClass::Material]);
    assert_eq!(existing_pixels(&ctx, &output).await, old_pixels);
    assert_eq!(
        consumer.stats().working_set_bytes,
        shared + material + frame_upload
    );
    assert!(completion.complete());
    assert_eq!(consumer.stats().working_set_bytes, shared + material);
    second.update(&fixture.projection, &fixture.source).unwrap();
    near(
        at(
            &pixels(&ctx, &second, &mut view, &output, camera()).await,
            32,
            32,
        ),
        [0, 255, 0, 255],
    );
    assert!(consumer.stats().working_set_bytes >= shared + material);
    assert!(consumer.stats().working_set_bytes <= limits.max_working_set_bytes);
    validation(scope).await;
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn scoped_scene_renderers_share_working_set_and_keep_inflight_cost_after_close_native() {
    pollster::block_on(
        scoped_scene_renderers_share_working_set_and_keep_inflight_cost_after_close(),
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn failed_candidate_batch_admission_never_uploads_partial_shared_resources() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut fixture = Fixture::new(1);
    let (cost, auxiliary, view_targets, frame_upload) =
        fixture_residency_cost(&ctx, &fixture).await;
    let initial = auxiliary
        + cost.geometry_bytes
        + cost.texture_bytes
        + cost.material_upload_bytes
        + view_targets;
    let consumer = ctx
        .device_resources()
        .scoped_consumer(
            "gpu-test/batch-admission",
            ConsumerKind::Scene,
            ConsumerBudgetLimits {
                max_working_set_bytes: initial + cost.texture_bytes + frame_upload,
                max_resources: 64,
            },
        )
        .unwrap();
    let mut renderer =
        StaticSceneRenderer::with_consumer(&ctx, StaticSceneLimits::default(), consumer.clone())
            .unwrap();
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
    let output = target(&ctx);
    let (prior, completion) =
        pixels_with_delayed_completion(&ctx, &renderer, &mut view, &output, None).await;
    assert_eq!(consumer.stats().working_set_bytes, initial + frame_upload);
    fixture.replace_texture([0, 255, 0, 255].repeat(4).try_into().unwrap());
    let changed_material =
        fixture.add_material(fixture.source.materials[&fixture.material].clone());
    fixture.projection.draws[0].material = Some(reference(changed_material));
    // The new texture alone fits. Its material uniform does not: a sequential upload-then-
    // admission implementation would create an observable partial shared-pool allocation.
    let stats = renderer.stats();
    let pools = renderer.shared_pool_stats();
    let physical = ctx.device_resources().budget().stats().by_class;
    let logical = consumer.stats();
    let error = renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap_err();
    assert!(
        matches!(
            error,
            StaticRenderError::ResourceBudget(ResourceBudgetError::ConsumerBudgetExceeded)
        ),
        "{error}"
    );
    assert_eq!(renderer.stats(), stats);
    assert_eq!(renderer.shared_pool_stats(), pools);
    let after = ctx.device_resources().budget().stats().by_class;
    for class in [ResourceClass::Geometry, ResourceClass::Texture] {
        assert_eq!(after[&class], physical[&class]);
    }
    // Completed probe-frame uniforms may retire independently; failed admission cannot add any.
    assert!(after[&ResourceClass::Material] <= physical[&ResourceClass::Material]);
    assert_eq!(ctx.device_resources().budget().stats().reservations, 0);
    assert_eq!(consumer.stats(), logical);
    assert!(completion.complete());
    assert_eq!(
        pixels(&ctx, &renderer, &mut view, &output, camera()).await,
        prior
    );
    validation(scope).await;
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn failed_candidate_batch_admission_never_uploads_partial_shared_resources_native() {
    pollster::block_on(failed_candidate_batch_admission_never_uploads_partial_shared_resources());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn canonical_version_changes_reuse_identical_gpu_representations_without_cpu_payloads() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut fixture = Fixture::new(1);
    let mut first = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    first.update(&fixture.projection, &fixture.source).unwrap();
    let mut first_view = StaticSceneView::new(&first, StaticViewLimits::default());
    let before = pixels(&ctx, &first, &mut first_view, &target(&ctx), camera()).await;
    let pools_before = first.shared_pool_stats();
    let reads_before = fixture.source.reads.get();
    let mut renamed = fixture.source.models[&fixture.model].clone();
    renamed.nodes[0].name = "Renamed in another canonical model revision".into();
    let changed_model = ResourceVersion {
        asset: fixture.model.asset,
        revision: fixture.ids.generate(),
    };
    assert_eq!(
        renamed.primitive_fingerprint(&local("primitive")).unwrap(),
        fixture.source.models[&fixture.model]
            .primitive_fingerprint(&local("primitive"))
            .unwrap()
    );
    fixture.source.models.insert(changed_model, renamed);
    fixture
        .source
        .heads
        .insert(changed_model.asset, changed_model);
    fixture.projection.draws[0]
        .geometry
        .model_mut()
        .unwrap()
        .model = changed_model;
    let changed_texture = fixture.replace_texture([255, 0, 0, 255].repeat(4).try_into().unwrap());
    assert_ne!(changed_texture, fixture.texture);
    assert_eq!(
        fixture.source.textures[&changed_texture]
            .mip_fingerprint()
            .unwrap(),
        fixture.source.textures[&fixture.texture]
            .mip_fingerprint()
            .unwrap()
    );
    fixture.source.blocks.clear();
    let mut second = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    second.update(&fixture.projection, &fixture.source).unwrap();
    assert_eq!(second.stats().geometry_upload_bytes, 0);
    assert_eq!(second.stats().texture_upload_bytes, 0);
    assert_eq!(second.stats().geometry_decode_bytes, 0);
    assert_eq!(second.stats().texture_decode_bytes, 0);
    assert_eq!(second.stats().shared_geometry_hits, 1);
    assert_eq!(second.stats().shared_texture_hits, 1);
    let pools_after = second.shared_pool_stats();
    assert_eq!(pools_after.0.allocations, pools_before.0.allocations);
    assert_eq!(pools_after.1.allocations, pools_before.1.allocations);
    assert_eq!(fixture.source.reads.get(), reads_before);
    let mut second_view = StaticSceneView::new(&second, StaticViewLimits::default());
    assert_eq!(
        pixels(&ctx, &second, &mut second_view, &target(&ctx), camera()).await,
        before
    );
    let charged = ctx.device_resources().budget().stats().by_class;
    assert_eq!(
        charged[&ResourceClass::Geometry],
        first.stats().geometry_bytes
    );
    assert_eq!(
        charged[&ResourceClass::Texture],
        first.stats().texture_bytes
    );
    validation(scope).await;
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn canonical_version_changes_reuse_identical_gpu_representations_without_cpu_payloads_native() {
    pollster::block_on(
        canonical_version_changes_reuse_identical_gpu_representations_without_cpu_payloads(),
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn static_auxiliary_is_device_shared_and_only_compiles_drawn_variants() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut first = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    let mut second = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    let initial = first.shared_auxiliary_stats();
    assert_eq!(initial.pipeline_creations, 0);
    assert_eq!(initial.builtin_uploads, 1);
    assert_eq!(initial.studio_uploads, 0);
    assert_eq!(initial.layout_objects, 5);
    assert!(initial.measurable_bytes > 100);
    let mut fixture = Fixture::new(1);
    first.update(&fixture.projection, &fixture.source).unwrap();
    second.update(&fixture.projection, &fixture.source).unwrap();
    assert_eq!(first.shared_auxiliary_stats().pipeline_creations, 0);
    let mut a = StaticSceneView::new(&first, StaticViewLimits::default());
    let mut b = StaticSceneView::new(&second, StaticViewLimits::default());
    let output = target(&ctx);
    let baseline = pixels(&ctx, &first, &mut a, &output, camera()).await;
    let after_first = first.shared_auxiliary_stats();
    assert_eq!(after_first.pipeline_creations, 2); // opaque mesh + tonemap only
    near(at(&baseline, 32, 32), [255, 0, 0, 255]);
    assert_eq!(
        pixels(&ctx, &second, &mut b, &output, camera()).await,
        baseline
    );
    assert_eq!(second.shared_auxiliary_stats(), after_first);
    // Camera remains view-local while immutable pipeline/sampler resources stay shared.
    let mut away = camera();
    away.view_projection[3][0] = 3.;
    assert_ne!(pixels(&ctx, &second, &mut b, &output, away).await, baseline);
    assert_eq!(
        pixels(&ctx, &first, &mut a, &output, camera()).await,
        baseline
    );
    assert_eq!(first.shared_auxiliary_stats(), after_first);
    // Mirror is exactly one additional front-face variant, not another group of eight.
    fixture.projection.draws[0].world = world([-1., 1., 1.], [0., 0., 0.5]);
    second.update(&fixture.projection, &fixture.source).unwrap();
    pixels(&ctx, &second, &mut b, &output, camera()).await;
    assert_eq!(first.shared_auxiliary_stats().pipeline_creations, 3);
    first
        .set_studio_environment(&mut a, Some(StudioEnvironment::default()))
        .unwrap();
    let studio = first.shared_auxiliary_stats();
    assert_eq!(studio.studio_uploads, 1);
    assert_eq!(studio.pipeline_creations, 3); // lighting alone doesn't request background
    assert_eq!(studio.measurable_bytes - initial.measurable_bytes, 274_416);
    second
        .set_studio_environment(&mut b, Some(StudioEnvironment::default()))
        .unwrap();
    assert_eq!(second.shared_auxiliary_stats(), studio);
    assert_eq!(
        ctx.device_resources().budget().stats().by_class[&ResourceClass::PipelineAuxiliary],
        studio.measurable_bytes
    );
    validation(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn static_auxiliary_is_device_shared_and_only_compiles_drawn_variants_native() {
    pollster::block_on(static_auxiliary_is_device_shared_and_only_compiles_drawn_variants());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn studio_budget_rejection_preserves_existing_view() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let fixture = Fixture::new(1);
    let (cost, auxiliary, view_targets, frame_upload) =
        fixture_residency_cost(&ctx, &fixture).await;
    let consumer = ctx
        .device_resources()
        .budget()
        .register_consumer(
            ConsumerKind::Asset,
            ConsumerBudgetLimits {
                max_working_set_bytes: auxiliary
                    + cost.geometry_bytes
                    + cost.texture_bytes
                    + cost.material_upload_bytes
                    + view_targets
                    + frame_upload,
                max_resources: 32,
            },
        )
        .unwrap();
    let mut renderer =
        StaticSceneRenderer::with_consumer(&ctx, StaticSceneLimits::default(), consumer.clone())
            .unwrap();
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
    let output = target(&ctx);
    let before = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    let stats = renderer.shared_auxiliary_stats();
    let charge = consumer.stats();
    assert!(matches!(
        renderer.set_studio_environment(&mut view, Some(StudioEnvironment::default())),
        Err(StaticRenderError::ResourceBudget(
            ResourceBudgetError::ConsumerBudgetExceeded
        ))
    ));
    assert_eq!(view.studio_environment(), None);
    assert_eq!(renderer.shared_auxiliary_stats(), stats);
    assert_eq!(consumer.stats(), charge);
    assert_eq!(
        pixels(&ctx, &renderer, &mut view, &output, camera()).await,
        before
    );
    validation(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn studio_budget_rejection_preserves_existing_view_native() {
    pollster::block_on(studio_budget_rejection_preserves_existing_view());
}

#[path = "static_scene/shadow.rs"]
mod shadow_tests;

#[path = "static_scene/dynamic_view.rs"]
mod dynamic_view_tests;

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn fixed_static_initialization_obeys_frame_allowance_and_shared_hits_are_free() {
    use render::core::frame_resources::{FrameResourceBudget, FrameResourceLimits};
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let consumer = ctx
        .device_resources()
        .budget()
        .register_consumer(ConsumerKind::Scene, Default::default())
        .unwrap();
    let before = ctx.device_resources().budget().stats();
    let mut tiny = FrameResourceBudget::new(FrameResourceLimits {
        cpu_prepare_bytes: 0,
        upload_bytes: 4096,
    });
    assert!(matches!(
        StaticSceneRenderer::with_consumer_and_frame_budget(
            &ctx,
            Default::default(),
            consumer.clone(),
            &mut tiny
        ),
        Err(StaticRenderError::InitializationBudgetExceeded {
            required: 16_484,
            limit: 4096
        })
    ));
    assert_eq!(tiny.stats().dynamic_upload_reserved_bytes, 0);
    assert_eq!(
        ctx.device_resources().budget().stats(),
        before,
        "reject before any layout/builtin allocation"
    );
    let mut full = FrameResourceBudget::new(FrameResourceLimits {
        cpu_prepare_bytes: 0,
        upload_bytes: 16_484,
    });
    full.reserve_dynamic_upload(1).unwrap();
    assert!(
        StaticSceneRenderer::with_consumer_and_frame_budget(
            &ctx,
            Default::default(),
            consumer.clone(),
            &mut full
        )
        .unwrap()
        .is_none()
    );
    assert_eq!(full.stats().dynamic_upload_reserved_bytes, 1);
    assert_eq!(ctx.device_resources().budget().stats(), before);
    let mut frame = FrameResourceBudget::new(FrameResourceLimits {
        cpu_prepare_bytes: 0,
        upload_bytes: 16_484,
    });
    let first = StaticSceneRenderer::with_consumer_and_frame_budget(
        &ctx,
        Default::default(),
        consumer.clone(),
        &mut frame,
    )
    .unwrap()
    .unwrap();
    assert_eq!(frame.stats().dynamic_upload_reserved_bytes, 16_484);
    assert_eq!(first.shared_auxiliary_stats().builtin_uploads, 1);
    let mut zero = FrameResourceBudget::new(FrameResourceLimits {
        cpu_prepare_bytes: 0,
        upload_bytes: 0,
    });
    let second = StaticSceneRenderer::with_consumer_and_frame_budget(
        &ctx,
        Default::default(),
        consumer,
        &mut zero,
    )
    .unwrap()
    .unwrap();
    assert_eq!(zero.stats().dynamic_upload_reserved_bytes, 0);
    assert_eq!(second.shared_auxiliary_stats().builtin_uploads, 1);
    let mut view = StaticSceneView::try_new(&second, Default::default()).unwrap();
    pixels(&ctx, &second, &mut view, &target(&ctx), camera()).await;
    validation(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn fixed_static_initialization_obeys_frame_allowance_and_shared_hits_are_free_native() {
    pollster::block_on(
        fixed_static_initialization_obeys_frame_allowance_and_shared_hits_are_free(),
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn studio_initialization_defers_display_atomically_and_charges_once() {
    use cell_3d::display::{DisplayPreset, DisplayRequest, ViewPurpose};
    use render::core::frame_resources::{FrameResourceBudget, FrameResourceLimits};
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let renderer = StaticSceneRenderer::new(&ctx, Default::default());
    let mut view = StaticSceneView::try_new(&renderer, Default::default()).unwrap();
    view.set_preview_light_intensity(0.25).unwrap();
    let target = target(&ctx);
    let prior = pixels(&ctx, &renderer, &mut view, &target, camera()).await;
    let old_shading = view.shading();
    let old_shadow = view.shadow_status();
    let stats = renderer.shared_auxiliary_stats();
    let mut request = DisplayRequest::preset(DisplayPreset::AssetStudio, ViewPurpose::ModelPreview);
    request.exposure = 2.;
    request.shadows = true;
    request.studio_light_intensity = 1.75;
    request.environment_intensity = 0.65;
    request.environment_rotation_radians = 0.4;
    let plan =
        ResolvedRenderPlan::resolve(request, Default::default(), Default::default()).unwrap();
    let mut tiny = FrameResourceBudget::new(FrameResourceLimits {
        cpu_prepare_bytes: 0,
        upload_bytes: 4096,
    });
    assert!(matches!(
        plan.apply_to_view_with_budget(&renderer, &mut view, &mut tiny),
        Err(StaticRenderError::InitializationBudgetExceeded {
            required: 274_416,
            limit: 4096
        })
    ));
    assert_eq!(view.shading(), old_shading);
    assert_eq!(view.studio_environment(), None);
    assert_eq!(view.preview_light_intensity(), 0.25);
    assert_eq!(renderer.shared_auxiliary_stats(), stats);
    let mut occupied = FrameResourceBudget::new(FrameResourceLimits {
        cpu_prepare_bytes: 0,
        upload_bytes: 274_416,
    });
    occupied.reserve_dynamic_upload(1).unwrap();
    assert!(
        !plan
            .apply_to_view_with_budget(&renderer, &mut view, &mut occupied)
            .unwrap()
    );
    assert_eq!(view.shading(), old_shading);
    assert_eq!(view.studio_environment(), None);
    assert_eq!(view.preview_light_intensity(), 0.25);
    assert_eq!(occupied.stats().dynamic_upload_reserved_bytes, 1);
    assert_eq!(renderer.shared_auxiliary_stats(), stats);
    assert_eq!(
        pixels(&ctx, &renderer, &mut view, &target, camera()).await,
        prior
    );
    assert_eq!(view.shadow_status(), old_shadow);
    let mut admitted = FrameResourceBudget::new(FrameResourceLimits {
        cpu_prepare_bytes: 0,
        upload_bytes: 274_416,
    });
    assert!(
        plan.apply_to_view_with_budget(&renderer, &mut view, &mut admitted)
            .unwrap()
    );
    assert_eq!(admitted.stats().dynamic_upload_reserved_bytes, 274_416);
    assert_eq!(view.studio_environment().unwrap().intensity, 0.65);
    assert_eq!(view.studio_environment().unwrap().rotation_radians, 0.4);
    assert_eq!(view.preview_light_intensity(), 1.75);
    assert_eq!(view.shading().exposure, 2.);
    assert_eq!(renderer.shared_auxiliary_stats().studio_uploads, 1);
    let second = StaticSceneRenderer::new(&ctx, Default::default());
    let mut second_view = StaticSceneView::try_new(&second, Default::default()).unwrap();
    let mut zero = FrameResourceBudget::new(FrameResourceLimits {
        cpu_prepare_bytes: 0,
        upload_bytes: 0,
    });
    assert!(
        plan.apply_to_view_with_budget(&second, &mut second_view, &mut zero)
            .unwrap()
    );
    assert_eq!(zero.stats().dynamic_upload_reserved_bytes, 0);
    assert_eq!(second.shared_auxiliary_stats().studio_uploads, 1);
    pixels(&ctx, &second, &mut second_view, &target, camera()).await;
    validation(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn studio_initialization_defers_display_atomically_and_charges_once_native() {
    pollster::block_on(studio_initialization_defers_display_atomically_and_charges_once());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn generated_mesh_and_world_lines_render_without_models_reuse_and_obey_depth() {
    use cell_3d::{document::*, parametric::*};
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut ids = SequenceIdGenerator::new(887_000);
    let mut scene = SceneDocument::new("Generated GPU");
    let cube_entity = scene.create_entity(&mut ids, None, "Cube").unwrap();
    let cube = ids.generate();
    scene
        .entities
        .get_mut(&cube_entity)
        .unwrap()
        .components
        .push(cube);
    scene.components.insert(
        cube,
        SceneComponent {
            id: cube,
            entity: cube_entity,
            kind: ParametricMesh::Cube(CubeMesh {
                length: 0.7,
                width: 0.7,
                height: 0.7,
                ..Default::default()
            })
            .into_component(),
        },
    );
    let transform = scene.entities[&cube_entity].components[0];
    if let SceneComponentKind::Transform(value) =
        &mut scene.components.get_mut(&transform).unwrap().kind
    {
        value.translation = [0., 0., 0.4];
    }
    let line_entity = scene.create_entity(&mut ids, None, "Line").unwrap();
    let line_id = ids.generate();
    let mut curve = CurvePreset::BezierCurve.default_curve(&mut ids);
    curve.output = CurveOutput::Line {
        width_pixels: 6.,
        color_linear: [1., 0., 0.],
    };
    let points = &mut curve.splines[0].bezier_points;
    points[0].co = [-0.9, 0., 0.8];
    points[0].handle_left = [-1.4, 0., 0.8];
    points[0].handle_right = [-0.4, 0., 0.8];
    points[1].co = [0.9, 0., 0.8];
    points[1].handle_left = [0.4, 0., 0.8];
    points[1].handle_right = [1.4, 0., 0.8];
    scene
        .entities
        .get_mut(&line_entity)
        .unwrap()
        .components
        .push(line_id);
    scene.components.insert(
        line_id,
        SceneComponent {
            id: line_id,
            entity: line_entity,
            kind: curve.into_component(),
        },
    );
    let mut projection =
        project_static_scene(&scene, &Default::default(), Default::default(), &|| false).unwrap();
    let mut source = Source::default();
    for (key, value) in &projection.generated {
        if let GeneratedCurve::Tube(mesh) = value.as_ref() {
            source.generated_primitives.insert(
                key.clone(),
                Arc::new(VerifiedPrimitive::from_generated(mesh).unwrap()),
            );
        }
    }
    assert!(source.models.is_empty());
    let mut renderer = StaticSceneRenderer::new(&ctx, Default::default());
    renderer.update(&projection, &source).unwrap();
    assert_eq!(renderer.stats().geometries, 1);
    let mut view = StaticSceneView::new(&renderer, Default::default());
    view.set_shading(ShadingSettings {
        mode: ShadingMode::FlatColor,
        ..Default::default()
    });
    let output = target(&ctx);
    let behind = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    let center = at(&behind, 32, 32);
    let outside = at(&behind, 53, 32);
    assert!(
        center[1] > 60,
        "opaque generated Cube must occlude Line: {center:?}"
    );
    assert!(
        outside[0] > 100 && outside[1] < 10,
        "world Line remains visible beyond Cube: {outside:?}"
    );
    // The generated builtin remains gray in unlit/flat views and becomes genuinely PBR lit
    // under StudioLights. No material descriptor or Catalog asset is supplied by this source.
    let mut cube_only = projection.clone();
    cube_only.lines.clear();
    cube_only.bounds = Some(WorldBounds {
        min: [-0.35, -0.35, 0.05],
        max: [0.35, 0.35, 0.75],
    });
    renderer.update(&cube_only, &source).unwrap();
    view.set_shading(ShadingSettings {
        mode: ShadingMode::BaseColor,
        ..Default::default()
    });
    let neutral = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    near(at(&neutral, 32, 32), [188, 188, 188, 255]);
    let mut orbit = OrbitCamera::default();
    orbit.fit(cube_only.bounds, math::Vec2::splat(64.)).unwrap();
    view.set_shading(ShadingSettings {
        mode: ShadingMode::MaterialPreview,
        ..Default::default()
    });
    let lit = pixels(
        &ctx,
        &renderer,
        &mut view,
        &output,
        orbit.camera(math::Vec2::splat(64.)).unwrap(),
    )
    .await;
    let face_colors: std::collections::BTreeSet<_> = lit
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[3] == 255 && p[0] > 30 && p[1] > 30 && p[2] > 30)
        .map(|p| (p[0] / 8, p[1] / 8, p[2] / 8))
        .collect();
    assert!(
        face_colors.len() > 3,
        "neutral generated PBR shows differentiated lit faces: {face_colors:?}"
    );
    assert!(source.materials.is_empty() && source.models.is_empty());
    renderer.update(&projection, &source).unwrap();
    view.set_shading(ShadingSettings {
        mode: ShadingMode::FlatColor,
        ..Default::default()
    });
    projection.lines[0].world = world([1.; 3], [0., 0., -0.8]);
    renderer.update(&projection, &source).unwrap();
    assert_eq!(renderer.stats().geometry_upload_bytes, 0);
    assert_eq!(renderer.stats().geometry_cache_hits, 1);
    let front = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    let center = at(&front, 32, 32);
    assert!(
        center[0] > 100 && center[1] < 10,
        "Line in front of Cube must be red: {center:?}"
    );
    projection.draws.clear();
    renderer.update(&projection, &source).unwrap();
    let only_line = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    assert!(at(&only_line, 32, 32)[0] > 100);
    assert_eq!(renderer.stats().geometries, 0);
    let visible_rows = (0..HEIGHT)
        .filter(|&y| at(&only_line, 32, y as usize)[0] > 100)
        .count();
    assert!(
        (5..=7).contains(&visible_rows),
        "fixed six-pixel Line width: {visible_rows}"
    );
    validation(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn generated_mesh_and_world_lines_render_without_models_reuse_and_obey_depth_native() {
    pollster::block_on(generated_mesh_and_world_lines_render_without_models_reuse_and_obey_depth());
}

#[path = "static_scene_gpu/transmission.rs"]
mod transmission;

#[path = "static_scene_gpu/subsurface.rs"]
mod subsurface;

#[path = "static_scene_gpu/sheen.rs"]
mod sheen;
