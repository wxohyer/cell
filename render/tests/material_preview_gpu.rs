//! Material-preview pixels, through the same model-only API used by thumbnail hosts.
//! Native and browser wrappers execute the same asynchronous GPU acceptance bodies.
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

use cell_3d::{asset::*, projection::*};
use cell_graphics::paint_image::ExternalImageId;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use db::BlobId;
use math::core::Affine3d;
use render::{RenderContext, UiMeshRenderer, three_d::*, ui::external_image::ExternalImageTarget};
use std::{cell::Cell, collections::BTreeMap, sync::Arc};

const EDGE: u32 = 64;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
// Each constant coordinate is safely inside a different texel of a nearest-sampled 4x4 image.
const UV: [[f32; 2]; 4] = [
    [0.125, 0.125],
    [0.375, 0.125],
    [0.125, 0.375],
    [0.625, 0.625],
];
const USAGES: [TextureUsage; 5] = [
    TextureUsage::BaseColor,
    TextureUsage::MetallicRoughness,
    TextureUsage::Normal,
    TextureUsage::Occlusion,
    TextureUsage::Emissive,
];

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
        .expect("material-preview acceptance requires a real GPU adapter");
    #[cfg(target_arch = "wasm32")]
    wasm_bindgen_test::console_log!("material-preview GPU: {:?}", adapter.get_info());
    #[cfg(not(target_arch = "wasm32"))]
    eprintln!("material-preview GPU: {:?}", adapter.get_info());
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        })
        .await
        .expect("material-preview acceptance requires a real GPU device");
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
fn identity_uv() -> TextureTransform {
    TextureTransform {
        offset: [0.; 2],
        scale: [1.; 2],
        rotation: 0.,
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
fn floats(values: impl IntoIterator<Item = f32>) -> Vec<u8> {
    values.into_iter().flat_map(f32::to_le_bytes).collect()
}
fn triangle(normal: [f32; 3]) -> (ModelAsset, Vec<u8>) {
    let mut bytes = Vec::new();
    let positions = append(
        &mut bytes,
        ElementFormat::F32x3,
        floats([-0.8, -0.8, 0.5, 0.8, -0.8, 0.5, 0., 0.8, 0.5]),
    );
    let normals = append(&mut bytes, ElementFormat::F32x3, floats(normal.repeat(3)));
    let tangents = append(
        &mut bytes,
        ElementFormat::F32x4,
        floats([1., 0., 0., 1.].repeat(3)),
    );
    let texcoords = UV
        .into_iter()
        .map(|uv| append(&mut bytes, ElementFormat::F32x2, floats(uv.repeat(3))))
        .collect();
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
            name: "Material test triangle".into(),
            parent: None,
            transform: Transform::default(),
            mesh: Some(local("mesh")),
        }],
        meshes: vec![ModelMesh {
            id: local("mesh"),
            primitives: vec![MeshPrimitive {
                id: local("primitive"),
                positions,
                normals: Some(normals),
                tangents: Some(tangents),
                texcoords,
                colors: None,
                indices,
                material_slot: None,
                joints: None,
                weights: None,
                bounds: Bounds {
                    min: [-1., -1., 0.5],
                    max: [1., 1., 0.5],
                },
            }],
        }],
        material_slots: vec![],
    };
    model.validate().unwrap();
    (model, bytes)
}
fn pbr() -> MaterialAsset {
    MaterialAsset {
        model: MaterialModel::Pbr {
            base_color: [0.65, 0.35, 0.15, 1.],
            metallic: 0.5,
            roughness: 0.65,
            emissive: [0.; 3],
            normal_scale: 1.,
            occlusion_strength: 1.,
            extensions: cell_3d::asset::PbrExtensions::NEUTRAL,
        },
        alpha: AlphaMode::Opaque,
        double_sided: false,
        textures: vec![],
    }
}
fn for_usage(usage: TextureUsage) -> MaterialAsset {
    let mut material = pbr();
    if let MaterialModel::Pbr {
        metallic,
        roughness,
        emissive,
        ..
    } = &mut material.model
    {
        if usage == TextureUsage::MetallicRoughness {
            // Exercise the full map range. With factors .5/.65, the selected
            // roughness/metallic pair nearly cancels the wrong-UV pair's BRDF
            // change under the fixed lights, making that negative control weak.
            *metallic = 1.;
            *roughness = 1.;
        }
        if usage == TextureUsage::Occlusion {
            // Off-specular smooth metal leaves a measurable ambient-only contribution.
            *metallic = 1.;
            *roughness = 0.03;
        }
        if usage == TextureUsage::Emissive {
            *emissive = [0.35; 3];
        }
    }
    material
}
fn binding(
    usage: TextureUsage,
    texture: ResourceVersion,
    uv_set: u8,
    transform: TextureTransform,
) -> TextureBinding {
    let (color_space, channels) = match usage {
        TextureUsage::BaseColor => (ColorSpace::Srgb, TextureChannels::Rgba),
        TextureUsage::MetallicRoughness => (
            ColorSpace::Linear,
            TextureChannels::RoughnessGreenMetallicBlue,
        ),
        TextureUsage::Normal => (ColorSpace::Linear, TextureChannels::NormalRgbPositiveY),
        TextureUsage::Occlusion => (ColorSpace::Linear, TextureChannels::Red),
        TextureUsage::Emissive => (ColorSpace::Srgb, TextureChannels::Rgb),
        TextureUsage::SpecularWeight => (ColorSpace::Linear, TextureChannels::Alpha),
        TextureUsage::SpecularColor => (ColorSpace::Srgb, TextureChannels::Rgb),
        TextureUsage::MatCap => unreachable!("MatCap uses a separate fixture"),
    };
    TextureBinding {
        id: local(&format!("map-{usage:?}")),
        texture: reference(texture),
        usage,
        color_space,
        channels,
        uv_set,
        transform,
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
    blocks: BTreeMap<BlobId, Vec<u8>>,
    reads: Cell<usize>,
}
impl SceneRenderSource for Source {
    fn resolve(&self, r: &AssetRef) -> Option<ResourceVersion> {
        r.revision.map(|revision| ResourceVersion {
            asset: r.asset,
            revision,
        })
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
    projection: ModelProjection,
}
impl Fixture {
    fn new() -> Self {
        let mut ids = SequenceIdGenerator::new(950_000);
        let model = version(&mut ids);
        let (document, bytes) = triangle([0., 0., 1.]);
        let source = Source {
            models: BTreeMap::from([(model, document)]),
            blocks: BTreeMap::from([(BlobId::for_bytes(&bytes), bytes)]),
            ..Default::default()
        };
        Self {
            ids,
            source,
            projection: ModelProjection {
                model,
                draws: vec![ProjectedModelPrimitive {
                    node: local("node"),
                    geometry: PrimitiveKey {
                        model,
                        primitive: local("primitive"),
                    },
                    world: Affine3d::IDENTITY,
                    material: None,
                    skin_palette: None,
                }],
                bounds: Some(WorldBounds {
                    min: [-1., -1., 0.5],
                    max: [1., 1., 0.5],
                }),
                model_nodes: 1,
            },
        }
    }
    fn material(&mut self, material: MaterialAsset) {
        material.validate().unwrap();
        let key = version(&mut self.ids);
        self.source.materials.insert(key, material);
        self.projection.draws[0].material = Some(reference(key));
    }
    fn normal(&mut self, normal: [f32; 3]) {
        // RGB-decoded tangent-space vectors provide the direction oracle, but
        // an authored Model normal must satisfy the canonical unit-vector rule.
        let length = normal[0].hypot(normal[1]).hypot(normal[2]);
        assert!(length.is_finite() && length > 0.);
        let normal = normal.map(|value| value / length);
        let (document, bytes) = triangle(normal);
        let key = version(&mut self.ids);
        self.source.blocks.insert(BlobId::for_bytes(&bytes), bytes);
        self.source.models.insert(key, document);
        self.projection.model = key;
        self.projection.draws[0].geometry.model = key;
    }
    fn texture(&mut self, pixels: Vec<u8>) -> ResourceVersion {
        assert_eq!(pixels.len(), 4 * 4 * 4);
        let key = version(&mut self.ids);
        let blob = BlobId::for_bytes(&pixels);
        self.source.textures.insert(
            key,
            TextureAsset {
                encoding: cell_3d::asset::TextureEncoding::Raw,
                format: PixelFormat::Rgba8Unorm,
                origin: PixelOrigin::TopLeft,
                blocks: vec![DataBlock {
                    role: "pixels".into(),
                    blob,
                    len: 64,
                }],
                mips: vec![TextureMip {
                    width: 4,
                    height: 4,
                    chunks: vec![BlobSpan {
                        role: "pixels".into(),
                        offset: 0,
                        len: 64,
                    }],
                }],
            },
        );
        self.source.blocks.insert(blob, pixels);
        key
    }
    fn solid(&mut self, color: [u8; 4]) -> ResourceVersion {
        self.texture(color.repeat(16))
    }
}
fn target(ctx: &RenderContext<'_>) -> Arc<ExternalImageTarget> {
    UiMeshRenderer::new_with_format(ctx, FORMAT)
        .external_images_mut()
        .create_target(ExternalImageId::new(), EDGE, EDGE, FORMAT)
        .unwrap()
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
        forward: [0., 0., -1.],
    }
}
fn preview(view: &mut StaticSceneView) {
    view.set_shading(ShadingSettings {
        mode: ShadingMode::MaterialPreview,
        exposure: 1.,
        tone_mapping: false,
    });
}
async fn capture(
    ctx: &RenderContext<'_>,
    renderer: &mut StaticSceneRenderer,
    view: &mut StaticSceneView,
    output: &ExternalImageTarget,
    fixture: &Fixture,
) -> Vec<u8> {
    renderer
        .update_model(&fixture.projection, &fixture.source)
        .unwrap();
    read_pixels(ctx, renderer, view, output).await
}
async fn read_pixels(
    ctx: &RenderContext<'_>,
    renderer: &StaticSceneRenderer,
    view: &mut StaticSceneView,
    output: &ExternalImageTarget,
) -> Vec<u8> {
    read_pixels_with_camera(ctx, renderer, view, output, camera(), [0., 0., 0., 1.]).await
}
async fn read_pixels_with_camera(
    ctx: &RenderContext<'_>,
    renderer: &StaticSceneRenderer,
    view: &mut StaticSceneView,
    output: &ExternalImageTarget,
    camera: StaticCamera,
    clear: [f64; 4],
) -> Vec<u8> {
    let diagnostic_scope = std::env::var_os("CELL_ANISOTROPY_RASTER_OUTPUT")
        .map(|_| ctx.device().push_error_scope(wgpu::ErrorFilter::Validation));
    let mut encoder = ctx
        .device()
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("material-preview GPU acceptance"),
        });
    renderer
        .encode(view, &mut encoder, output, camera, clear)
        .unwrap();
    let (width, height) = output.size();
    let row_bytes = (width * 4).div_ceil(256) * 256;
    let buffer = ctx.device().create_buffer(&wgpu::BufferDescriptor {
        label: Some("material-preview RGBA readback"),
        size: u64::from(row_bytes * height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: output.texture(),
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row_bytes),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    let mut pins = ctx.device_resources().new_frame().unwrap();
    renderer.pin_frame(&mut pins).unwrap();
    view.pin_frame(&mut pins).unwrap();
    output.pin_frame(&mut pins).unwrap();
    ctx.device_resources()
        .submit_tracked(encoder.finish(), pins)
        .unwrap();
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
        .expect("material-preview readback timed out");
    rx.recv_async()
        .await
        .expect("GPU map callback dropped")
        .expect("GPU map failed");
    let rgba = {
        let mapped = buffer
            .slice(..)
            .get_mapped_range()
            .expect("GPU readback range must be mapped");
        mapped
            .chunks_exact(row_bytes as usize)
            .flat_map(|row| row[..width as usize * 4].iter().copied())
            .collect::<Vec<_>>()
    };
    buffer.unmap();
    if let Some(scope) = diagnostic_scope {
        let error = scope.pop().await;
        if let Some(root) = std::env::var_os("CELL_ANISOTROPY_RASTER_OUTPUT") {
            std::fs::create_dir_all(&root).unwrap();
            std::fs::write(
                std::path::Path::new(&root).join("last-readback.rgba8"),
                &rgba,
            )
            .unwrap();
        }
        eprintln!(
            "ANISO_RASTER_READBACK alpha_min={} alpha_max={} validation={error:?}",
            rgba.as_chunks::<4>().0.iter().map(|p| p[3]).min().unwrap(),
            rgba.as_chunks::<4>().0.iter().map(|p| p[3]).max().unwrap()
        );
        assert!(error.is_none(), "raster command validation: {error:?}");
    }
    if clear[3] == 1. {
        assert!(
            rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255),
            "thumbnail output must stay opaque"
        );
    }
    rgba
}
fn same_pixels(actual: &[u8], expected: &[u8], label: &str, tolerance: u8) {
    assert_eq!(actual.len(), expected.len());
    let max = actual
        .iter()
        .zip(expected)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap();
    assert!(
        max <= tolerance,
        "{label}: max channel error {max}, tolerance {tolerance}; center {:?} / {:?}",
        pixel(actual, 32, 32),
        pixel(expected, 32, 32)
    );
}
fn different_pixels(a: &[u8], b: &[u8], label: &str) {
    let count = a
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0.iter())
        .filter(|(a, b)| a[..3].iter().zip(&b[..3]).any(|(a, b)| a.abs_diff(*b) >= 3))
        .count();
    assert!(
        count > 600,
        "{label}: only {count} distinguishable pixels; center {:?} / {:?}",
        pixel(a, 32, 32),
        pixel(b, 32, 32)
    );
}
fn pixel(bytes: &[u8], x: usize, y: usize) -> &[u8] {
    let offset = (y * EDGE as usize + x) * 4;
    &bytes[offset..offset + 4]
}
async fn validation(scope: wgpu::ErrorScopeGuard) {
    let error = scope.pop().await;
    assert!(error.is_none(), "GPU validation error: {error:?}");
}
fn palette(usage: TextureUsage) -> Vec<u8> {
    (0..16)
        .flat_map(|index| texel(usage, index % 4, index / 4))
        .collect()
}
fn texel(usage: TextureUsage, x: usize, y: usize) -> [u8; 4] {
    let (x, y) = (x as u8, y as u8);
    match usage {
        TextureUsage::BaseColor | TextureUsage::Emissive => {
            [32 + 62 * x, 32 + 62 * y, 224 - 24 * x - 24 * y, 255]
        }
        TextureUsage::MetallicRoughness => [0, 32 + 62 * y, 32 + 62 * x, 255],
        TextureUsage::Normal => [72 + 40 * x, 72 + 40 * y, 224, 255],
        TextureUsage::Occlusion => [16 + 32 * x + 44 * y, 0, 0, 255],
        TextureUsage::MatCap | TextureUsage::SpecularWeight | TextureUsage::SpecularColor => {
            unreachable!("neutral rendering profile fixture")
        }
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn material_preview_distinguishes_metallic_and_roughness_and_reuses_model_resources() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
    preview(&mut view);
    let output = target(&ctx);
    let mut fixture = Fixture::new();
    let mut material = pbr();
    if let MaterialModel::Pbr {
        metallic,
        roughness,
        ..
    } = &mut material.model
    {
        *metallic = 0.;
        *roughness = 0.15;
    }
    fixture.material(material.clone());
    let dielectric = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
    assert_eq!(renderer.stats().draws, 1);
    assert!(
        renderer
            .diagnostics_for_shading(ShadingMode::MaterialPreview)
            .is_empty()
    );
    assert!(
        renderer
            .diagnostics_for_shading(ShadingMode::BaseColor)
            .iter()
            .any(|diagnostic| matches!(diagnostic, PreviewDiagnostic::PbrBaseColorOnly(_)))
    );
    assert!(
        pixel(&dielectric, 32, 32)[0] > 40,
        "model-only triangle must actually render"
    );
    if let MaterialModel::Pbr { metallic, .. } = &mut material.model {
        *metallic = 1.;
    }
    fixture.material(material.clone());
    let polished = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
    different_pixels(&dielectric, &polished, "metallic factor");
    if let MaterialModel::Pbr { roughness, .. } = &mut material.model {
        *roughness = 0.95;
    }
    fixture.material(material);
    let rough = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
    different_pixels(&polished, &rough, "roughness factor");
    let texture = fixture.solid([180, 120, 60, 255]);
    let mut textured = pbr();
    textured
        .textures
        .push(binding(TextureUsage::BaseColor, texture, 0, identity_uv()));
    fixture.material(textured);
    let initial = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
    assert_eq!(renderer.stats().texture_upload_bytes, 64);
    let reads = fixture.source.reads.get();
    let repeated = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
    same_pixels(&repeated, &initial, "unchanged model snapshot", 0);
    let stats = renderer.stats();
    assert_eq!(
        (
            stats.geometry_upload_bytes,
            stats.texture_upload_bytes,
            stats.material_upload_bytes
        ),
        (0, 0, 0)
    );
    assert_eq!(
        fixture.source.reads.get(),
        reads,
        "resource reuse must not reread geometry or texture bytes"
    );
    fixture.projection.draws[0].world =
        Affine3d::from_scale_rotation_translation([1.; 3], [0., 0., 0., 1.], [0.7, 0., 0.]);
    let moved = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
    different_pixels(&moved, &initial, "model node world transform");
    assert_eq!(fixture.source.reads.get(), reads);
    assert_eq!(renderer.stats().geometry_upload_bytes, 0);
    validation(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn material_preview_distinguishes_metallic_and_roughness_and_reuses_model_resources_native() {
    pollster::block_on(
        material_preview_distinguishes_metallic_and_roughness_and_reuses_model_resources(),
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn each_material_map_uses_its_own_uv_selection_and_full_transform() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
    preview(&mut view);
    let output = target(&ctx);
    let mut fixture = Fixture::new();
    for usage in USAGES {
        let atlas = fixture.texture(palette(usage));
        let mut material = for_usage(usage);
        // UV3 = (.625,.625), picking (2,2). An implementation hardcoded to UV0 sees (0,0).
        material
            .textures
            .push(binding(usage, atlas, 3, identity_uv()));
        fixture.material(material.clone());
        let selected = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
        let solid = fixture.solid(texel(usage, 2, 2));
        let mut expected = for_usage(usage);
        expected
            .textures
            .push(binding(usage, solid, 0, identity_uv()));
        fixture.material(expected);
        let reference = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
        same_pixels(
            &selected,
            &reference,
            &format!("{usage:?} UV3 selection"),
            1,
        );
        material.textures[0].uv_set = 0;
        fixture.material(material.clone());
        let wrong = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
        different_pixels(
            &selected,
            &wrong,
            &format!("{usage:?} UV fixture sensitivity"),
        );

        // Full transform, not just translation: UV1(.375,.125)*(.5,2) -> (.1875,.25);
        // rotate +90 degrees -> (-.25,.1875); offset (.875,.6875) -> (.625,.875), texel (2,3).
        material.textures[0].uv_set = 1;
        material.textures[0].transform = TextureTransform {
            offset: [0.875, 0.6875],
            scale: [0.5, 2.],
            rotation: std::f64::consts::FRAC_PI_2,
        };
        fixture.material(material.clone());
        let transformed = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
        let solid = fixture.solid(texel(usage, 2, 3));
        let mut expected = for_usage(usage);
        expected
            .textures
            .push(binding(usage, solid, 0, identity_uv()));
        fixture.material(expected);
        let reference = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
        same_pixels(
            &transformed,
            &reference,
            &format!("{usage:?} independent offset/scale/rotation"),
            1,
        );
        material.textures[0].transform = identity_uv();
        fixture.material(material);
        let wrong = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
        different_pixels(
            &transformed,
            &wrong,
            &format!("{usage:?} transform fixture sensitivity"),
        );
    }
    validation(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn each_material_map_uses_its_own_uv_selection_and_full_transform_native() {
    pollster::block_on(each_material_map_uses_its_own_uv_selection_and_full_transform());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn five_simultaneous_maps_do_not_overwrite_base_or_share_emissive_uvs() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
    preview(&mut view);
    let output = target(&ctx);
    let mut fixture = Fixture::new();
    let mut material = pbr();
    if let MaterialModel::Pbr { emissive, .. } = &mut material.model {
        *emissive = [0.2; 3];
    }
    let mut expected = material.clone();
    // Every map has its own binding; MR samples (0,2), while emissive samples (3,0).
    let cases = [
        (1, [0.25, 0.25], [2, 1]),
        (2, [0., 0.25], [0, 2]),
        (3, [0., -0.25], [2, 1]),
        (0, [0.25, 0.5], [1, 2]),
        (1, [0.5, 0.], [3, 0]),
    ];
    for (usage, (uv_set, offset, texel_xy)) in USAGES.into_iter().zip(cases) {
        let atlas = fixture.texture(palette(usage));
        material.textures.push(binding(
            usage,
            atlas,
            uv_set,
            TextureTransform {
                offset,
                ..identity_uv()
            },
        ));
        let solid = fixture.solid(texel(usage, texel_xy[0], texel_xy[1]));
        expected
            .textures
            .push(binding(usage, solid, 0, identity_uv()));
    }
    fixture.material(material.clone());
    let mapped = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
    fixture.material(expected);
    let reference = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
    same_pixels(&mapped, &reference, "five independent bindings", 1);
    // If emission were accidentally sampled using MR's coordinates this strong red output changes.
    material.textures[4].uv_set = material.textures[1].uv_set;
    material.textures[4].transform = material.textures[1].transform;
    fixture.material(material);
    let wrong = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
    different_pixels(&mapped, &wrong, "emissive versus MR UV fixture sensitivity");
    validation(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn five_simultaneous_maps_do_not_overwrite_base_or_share_emissive_uvs_native() {
    pollster::block_on(five_simultaneous_maps_do_not_overwrite_base_or_share_emissive_uvs());
}

fn srgb(byte: u8) -> f64 {
    let value = f64::from(byte) / 255.;
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn map_color_spaces_and_normal_xy_scale_match_untextured_materials() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
    preview(&mut view);
    let output = target(&ctx);
    let mut fixture = Fixture::new();
    let encoded = [200, 180, 240, 255];
    let texture = fixture.solid(encoded);
    for usage in USAGES {
        let mut material = for_usage(usage);
        material
            .textures
            .push(binding(usage, texture, 0, identity_uv()));
        let mut expected = material.clone();
        expected.textures.clear();
        if let MaterialModel::Pbr {
            base_color,
            metallic,
            roughness,
            emissive,
            occlusion_strength,
            ..
        } = &mut expected.model
        {
            match usage {
                TextureUsage::BaseColor => {
                    for (factor, byte) in base_color[..3].iter_mut().zip(encoded) {
                        *factor *= srgb(byte);
                    }
                }
                TextureUsage::MetallicRoughness => {
                    *metallic *= 240. / 255.;
                    *roughness *= 180. / 255.;
                }
                TextureUsage::Occlusion => {
                    // Grey occlusion at full strength equals black at 1-grey strength.
                    *occlusion_strength = 1. - 200. / 255.;
                }
                TextureUsage::Emissive => {
                    for (factor, byte) in emissive.iter_mut().zip(encoded) {
                        *factor *= srgb(byte);
                    }
                }
                TextureUsage::Normal | TextureUsage::MatCap => {}
                TextureUsage::SpecularWeight | TextureUsage::SpecularColor => {
                    unreachable!("neutral rendering profile fixture")
                }
            }
        }
        if usage == TextureUsage::Occlusion {
            let black = fixture.solid([0, 0, 0, 255]);
            expected
                .textures
                .push(binding(usage, black, 0, identity_uv()));
        }
        fixture.normal([0., 0., 1.]);
        fixture.material(material.clone());
        let mapped = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
        if usage == TextureUsage::Normal {
            // Authored normal oracle avoids reusing texture sampling or normal-scale shader code.
            fixture.normal([
                200. / 255. * 2. - 1.,
                180. / 255. * 2. - 1.,
                240. / 255. * 2. - 1.,
            ]);
        }
        fixture.material(expected.clone());
        let baked = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
        same_pixels(
            &mapped,
            &baked,
            &format!("{usage:?} declared color space"),
            2,
        );
        if usage == TextureUsage::Normal {
            fixture.normal([0., 0., 1.]);
            if let MaterialModel::Pbr { normal_scale, .. } = &mut material.model {
                *normal_scale = 0.;
            }
            fixture.material(material.clone());
            let zero = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
            fixture.material(expected.clone());
            let no_map = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
            same_pixels(
                &zero,
                &no_map,
                "normal scale zero suppresses XY perturbation",
                1,
            );
            different_pixels(&zero, &mapped, "normal scale zero fixture sensitivity");
            if let MaterialModel::Pbr { normal_scale, .. } = &mut material.model {
                *normal_scale = 2.;
            }
            fixture.material(material);
            let doubled = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
            fixture.normal([
                2. * (200. / 255. * 2. - 1.),
                2. * (180. / 255. * 2. - 1.),
                240. / 255. * 2. - 1.,
            ]);
            fixture.material(expected);
            let baked = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
            same_pixels(&doubled, &baked, "normal scale two multiplies XY, not Z", 2);
        }
    }
    // The same exact texture revision may supply both sRGB color and linear data maps.
    // It must use compatible sampling views, not duplicate bytes or force one color space.
    fixture.normal([0., 0., 1.]);
    let mut shared = pbr();
    if let MaterialModel::Pbr { emissive, .. } = &mut shared.model {
        *emissive = [0.1, 0.15, 0.2];
    }
    let mut expected = shared.clone();
    for usage in USAGES {
        shared
            .textures
            .push(binding(usage, texture, 0, identity_uv()));
    }
    fixture.material(shared);
    let mapped = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
    assert_eq!(
        renderer.stats().textures,
        1,
        "one texture revision needs only one allocation"
    );
    assert_eq!(renderer.stats().texture_bytes, 64);
    if let MaterialModel::Pbr {
        base_color,
        metallic,
        roughness,
        emissive,
        occlusion_strength,
        ..
    } = &mut expected.model
    {
        for (factor, byte) in base_color[..3].iter_mut().zip(encoded) {
            *factor *= srgb(byte);
        }
        for (factor, byte) in emissive.iter_mut().zip(encoded) {
            *factor *= srgb(byte);
        }
        *metallic *= 240. / 255.;
        *roughness *= 180. / 255.;
        *occlusion_strength = 1. - 200. / 255.;
    }
    let black = fixture.solid([0, 0, 0, 255]);
    expected
        .textures
        .push(binding(TextureUsage::Occlusion, black, 0, identity_uv()));
    fixture.normal([
        200. / 255. * 2. - 1.,
        180. / 255. * 2. - 1.,
        240. / 255. * 2. - 1.,
    ]);
    fixture.material(expected);
    let baked = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
    same_pixels(
        &mapped,
        &baked,
        "shared texture has independent sRGB and linear views",
        2,
    );
    validation(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn map_color_spaces_and_normal_xy_scale_match_untextured_materials_native() {
    pollster::block_on(map_color_spaces_and_normal_xy_scale_match_untextured_materials());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn base_color_mode_keeps_original_pixels_when_pbr_maps_and_factors_change() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
    view.set_shading(ShadingSettings {
        mode: ShadingMode::BaseColor,
        exposure: 1.,
        tone_mapping: false,
    });
    let output = target(&ctx);
    let mut fixture = Fixture::new();
    let texture = fixture.texture(palette(TextureUsage::BaseColor));
    let mut material = pbr();
    material.textures.push(binding(
        TextureUsage::BaseColor,
        texture,
        1,
        TextureTransform {
            offset: [0.25, 0.25],
            ..identity_uv()
        },
    ));
    fixture.material(material.clone());
    let initial = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
    assert!(pixel(&initial, 32, 32)[0] > 50);
    if let MaterialModel::Pbr {
        metallic,
        roughness,
        normal_scale,
        emissive,
        occlusion_strength,
        ..
    } = &mut material.model
    {
        *metallic = 1.;
        *roughness = 0.1;
        *normal_scale = 3.;
        *emissive = [5., 2., 8.];
        *occlusion_strength = 0.2;
    }
    for usage in USAGES.into_iter().skip(1) {
        let texture = fixture.texture(palette(usage));
        material.textures.push(binding(
            usage,
            texture,
            3,
            TextureTransform {
                offset: [-0.25, -0.5],
                ..identity_uv()
            },
        ));
    }
    fixture.material(material);
    view.set_shading(ShadingSettings {
        mode: ShadingMode::BaseColor,
        exposure: 1.,
        tone_mapping: true,
    });
    let changed = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
    same_pixels(
        &changed,
        &initial,
        "BaseColor ignores PBR lighting, extra maps and tone mapping",
        0,
    );
    preview(&mut view);
    let lit = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
    different_pixels(
        &lit,
        &initial,
        "MaterialPreview must apply the configured PBR inputs",
    );
    validation(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn base_color_mode_keeps_original_pixels_when_pbr_maps_and_factors_change_native() {
    pollster::block_on(base_color_mode_keeps_original_pixels_when_pbr_maps_and_factors_change());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn missing_uv_in_any_map_preserves_the_accepted_resources_and_pixels() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
    preview(&mut view);
    let output = target(&ctx);
    let mut fixture = Fixture::new();
    fixture.material(pbr());
    let accepted = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
    let stats = renderer.stats();
    let (mut document, bytes) = triangle([0., 0., 1.]);
    document.meshes[0].primitives[0].texcoords.truncate(1);
    document.validate().unwrap();
    let model = version(&mut fixture.ids);
    fixture.source.models.insert(model, document);
    fixture
        .source
        .blocks
        .insert(BlobId::for_bytes(&bytes), bytes);
    fixture.projection.model = model;
    fixture.projection.draws[0].geometry.model = model;
    for usage in USAGES {
        let texture = fixture.texture(palette(usage));
        for missing in 1..=3 {
            let mut material = for_usage(usage);
            material
                .textures
                .push(binding(usage, texture, missing, identity_uv()));
            fixture.material(material);
            let error = renderer
                .update_model(&fixture.projection, &fixture.source)
                .unwrap_err();
            assert!(
                matches!(
                    error,
                    StaticRenderError::Missing("material UV set in primitive")
                ),
                "{usage:?}/UV{missing} must fail at preparation, got {error}"
            );
            assert_eq!(
                renderer.stats(),
                stats,
                "failed update changed accepted resource stats"
            );
            let preserved = read_pixels(&ctx, &renderer, &mut view, &output).await;
            same_pixels(
                &preserved,
                &accepted,
                &format!("{usage:?}/UV{missing} failure recovery"),
                0,
            );
        }
    }
    validation(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn missing_uv_in_any_map_preserves_the_accepted_resources_and_pixels_native() {
    pollster::block_on(missing_uv_in_any_map_preserves_the_accepted_resources_and_pixels());
}

fn translated_palette(x: f32) -> Vec<[[f32; 4]; 4]> {
    vec![[
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [x, 0., 0., 1.],
    ]]
}
fn skinned_fixture() -> Fixture {
    let mut fixture = Fixture::new();
    fixture.material(pbr());
    let (mut model, mut bytes) = triangle([0., 0., 1.]);
    let joints = append(
        &mut bytes,
        ElementFormat::U16x4,
        [0_u16; 12].into_iter().flat_map(u16::to_le_bytes).collect(),
    );
    let weights = append(
        &mut bytes,
        ElementFormat::F32x4,
        floats([1., 0., 0., 0.].repeat(3)),
    );
    model.meshes[0].primitives[0].joints = Some(joints);
    model.meshes[0].primitives[0].weights = Some(weights);
    model.blocks[0] = DataBlock {
        role: "geometry".into(),
        blob: BlobId::for_bytes(&bytes),
        len: bytes.len() as u64,
    };
    let mut right = model.nodes[0].clone();
    right.id = local("right");
    model.nodes.push(right);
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
            joints: vec![local("joint")],
            parents: vec![None],
            rest_pose: vec![cell_3d::document::SceneTransform::default()],
        },
        bindings: vec![cell_3d::skinning::SkinBinding {
            skeleton: local("skeleton"),
            joint_nodes: vec![local("joint")],
            inverse_bind: vec![[
                [1., 0., 0., 0.],
                [0., 1., 0., 0.],
                [0., 0., 1., 0.],
                [0., 0., 0., 1.],
            ]],
        }],
    });
    model.validate().unwrap();
    let key = version(&mut fixture.ids);
    fixture.source.models.insert(key, model);
    fixture
        .source
        .blocks
        .insert(BlobId::for_bytes(&bytes), bytes);
    fixture.projection.model = key;
    fixture.projection.model_nodes = 3;
    fixture.projection.draws[0].geometry.model = key;
    fixture.projection.draws[0].world =
        Affine3d::from_scale_rotation_translation([0.25, 0.35, 1.], [0., 0., 0., 1.], [0.; 3]);
    fixture.projection.draws[0].skin_palette = Some(translated_palette(-1.6));
    let mut right = fixture.projection.draws[0].clone();
    right.node = local("right");
    right.skin_palette = Some(translated_palette(1.6));
    fixture.projection.draws.push(right);
    fixture
}
fn separated_skinned_pixels(rgba: &[u8], label: &str) {
    assert!(pixel(rgba, 19, 32)[0] > 40, "{label}: left palette missing");
    assert!(
        pixel(rgba, 44, 32)[0] > 40,
        "{label}: right palette missing"
    );
    assert_eq!(
        pixel(rgba, 32, 32),
        &[0, 0, 0, 255],
        "{label}: gap must remain empty"
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn shared_primitive_keeps_distinct_node_and_scene_instance_skin_palettes() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
    preview(&mut view);
    let output = target(&ctx);
    let mut fixture = skinned_fixture();
    let nodes = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
    separated_skinned_pixels(&nodes, "two Model nodes sharing one primitive");
    assert_eq!(
        (renderer.stats().draws, renderer.stats().geometries),
        (2, 1)
    );
    let reads = fixture.source.reads.get();
    // The existing Scene API legitimately has distinct author instances of the same Model node.
    // Only these test instances use author IDs; the thumbnail Model API above never needs them.
    let scene = SceneProjection {
        draws: fixture
            .projection
            .draws
            .iter()
            .map(|draw| StaticDraw {
                section_plane: None,
                id: DrawIdentity {
                    component: ProjectedComponentId::Author(fixture.ids.generate()),
                    node: local("node"),
                    primitive: draw.geometry.primitive.clone(),
                },
                entity: ProjectedEntityId::Author(fixture.ids.generate()),
                geometry: draw.geometry.clone().into(),
                world: draw.world,
                material: draw.material,
                cast_shadows: false,
                receive_shadows: false,
                skin_palette: draw.skin_palette.clone(),
            })
            .collect(),
        unique_primitives: 1,
        ..Default::default()
    };
    renderer.update(&scene, &fixture.source).unwrap();
    let instances = read_pixels(&ctx, &renderer, &mut view, &output).await;
    separated_skinned_pixels(
        &instances,
        "two Scene instances sharing the same Model node",
    );
    same_pixels(&instances, &nodes, "node and author instance palettes", 0);
    assert_eq!(
        fixture.source.reads.get(),
        reads,
        "palettes must reuse immutable geometry"
    );
    assert_eq!(renderer.stats().geometry_upload_bytes, 0);
    let mut moved = scene;
    moved.draws[1].skin_palette = Some(translated_palette(0.));
    renderer.update(&moved, &fixture.source).unwrap();
    let centered = read_pixels(&ctx, &renderer, &mut view, &output).await;
    assert!(
        pixel(&centered, 19, 32)[0] > 40,
        "unchanged left instance remains visible"
    );
    assert!(
        pixel(&centered, 32, 32)[0] > 40,
        "changed palette moves the right instance to center"
    );
    assert_eq!(pixel(&centered, 44, 32), &[0, 0, 0, 255]);
    validation(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn shared_primitive_keeps_distinct_node_and_scene_instance_skin_palettes_native() {
    pollster::block_on(shared_primitive_keeps_distinct_node_and_scene_instance_skin_palettes());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn studio_ibl_changes_material_without_background_and_restores_legacy() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
    preview(&mut view);
    view.set_preview_light_intensity(0.).unwrap();
    let output = target(&ctx);
    let mut fixture = Fixture::new();
    fixture.normal([0.22, 0.31, 0.925]);
    let mut material = pbr();
    if let MaterialModel::Pbr {
        metallic,
        roughness,
        ..
    } = &mut material.model
    {
        *metallic = 1.;
        *roughness = 0.05;
    }
    fixture.material(material.clone());
    let legacy = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
    assert_eq!(
        renderer.studio_environment_bytes(),
        0,
        "legacy callers do not upload a studio"
    );
    let settings = StudioEnvironment {
        intensity: 0.3,
        ..Default::default()
    };
    renderer
        .set_studio_environment(&mut view, Some(settings))
        .unwrap();
    let smooth = read_pixels(&ctx, &renderer, &mut view, &output).await;
    different_pixels(
        &smooth,
        &legacy,
        "IBL lights the material with direct lights and background disabled",
    );
    assert_eq!(pixel(&smooth, 0, 0), &[0, 0, 0, 255]);
    assert_eq!(renderer.studio_environment_bytes(), 274_416);
    let reads = fixture.source.reads.get();
    renderer
        .set_studio_environment(
            &mut view,
            Some(StudioEnvironment {
                background: true,
                ..settings
            }),
        )
        .unwrap();
    let background = read_pixels(&ctx, &renderer, &mut view, &output).await;
    assert_eq!(
        pixel(&background, 32, 32),
        pixel(&smooth, 32, 32),
        "background must not overwrite opaque model"
    );
    assert_ne!(pixel(&background, 0, 0), pixel(&smooth, 0, 0));
    assert_eq!(view.stats().environment_draw_calls, 1);
    view.set_preview_display(PreviewDisplay {
        grounded_environment: Some(cell_3d::render_recipe::GroundedBackground {
            capture_height: 2.,
            radius: 20.,
            ground_height: -10.,
            center: [3., 0.],
        }),
        ..Default::default()
    })
    .unwrap();
    let grounded = read_pixels(&ctx, &renderer, &mut view, &output).await;
    different_pixels(
        &grounded,
        &background,
        "grounded dome changes visible environment",
    );
    assert_eq!(
        pixel(&grounded, 32, 32),
        pixel(&background, 32, 32),
        "grounding cannot modify material reflection"
    );
    renderer
        .set_studio_environment(&mut view, Some(settings))
        .unwrap();
    let hidden_grounded = read_pixels(&ctx, &renderer, &mut view, &output).await;
    same_pixels(
        &hidden_grounded,
        &smooth,
        "hidden dome retains complete IBL and reflection",
        0,
    );
    view.set_preview_display(PreviewDisplay::default()).unwrap();
    renderer
        .set_studio_environment(
            &mut view,
            Some(StudioEnvironment {
                rotation_radians: std::f32::consts::PI,
                ..settings
            }),
        )
        .unwrap();
    let rotated = read_pixels(&ctx, &renderer, &mut view, &output).await;
    different_pixels(
        &smooth,
        &rotated,
        "reflection must follow environment rotation",
    );
    renderer
        .set_studio_environment(
            &mut view,
            Some(StudioEnvironment {
                intensity: 0.,
                ..settings
            }),
        )
        .unwrap();
    let dark = read_pixels(&ctx, &renderer, &mut view, &output).await;
    assert_eq!(
        pixel(&dark, 32, 32),
        &[0, 0, 0, 255],
        "zero environment and direct lights yield no radiance"
    );
    assert_eq!(
        fixture.source.reads.get(),
        reads,
        "view settings cannot reread source blocks"
    );
    renderer
        .set_studio_environment(&mut view, Some(settings))
        .unwrap();
    assert!(
        renderer
            .set_studio_environment(
                &mut view,
                Some(StudioEnvironment {
                    intensity: f32::NAN,
                    ..settings
                })
            )
            .is_err()
    );
    assert!(view.set_preview_light_intensity(f32::INFINITY).is_err());
    assert_eq!(view.studio_environment(), Some(settings));
    assert_eq!(view.preview_light_intensity(), 0.);
    same_pixels(
        &read_pixels(&ctx, &renderer, &mut view, &output).await,
        &smooth,
        "invalid settings preserve old pixels",
        0,
    );
    if let MaterialModel::Pbr { roughness, .. } = &mut material.model {
        *roughness = 0.9;
    }
    fixture.material(material.clone());
    let rough = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
    different_pixels(
        &smooth,
        &rough,
        "GGX prefilter changes smooth vs rough metal",
    );
    if let MaterialModel::Pbr { metallic, .. } = &mut material.model {
        *metallic = 0.;
    }
    fixture.material(material);
    let dielectric = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
    different_pixels(
        &rough,
        &dielectric,
        "diffuse dielectric differs from rough metal",
    );
    renderer.set_studio_environment(&mut view, None).unwrap();
    let without = read_pixels(&ctx, &renderer, &mut view, &output).await;
    let mut fresh = StaticSceneView::new(&renderer, StaticViewLimits::default());
    preview(&mut fresh);
    fresh.set_preview_light_intensity(0.).unwrap();
    same_pixels(
        &read_pixels(&ctx, &renderer, &mut fresh, &output).await,
        &without,
        "None restores original view shading",
        0,
    );
    // BaseColor stays independent of IBL, including normal/material factor variations.
    fresh.set_shading(ShadingSettings::default());
    let base = read_pixels(&ctx, &renderer, &mut fresh, &output).await;
    renderer
        .set_studio_environment(&mut fresh, Some(settings))
        .unwrap();
    same_pixels(
        &read_pixels(&ctx, &renderer, &mut fresh, &output).await,
        &base,
        "BaseColor compatibility",
        0,
    );
    assert_eq!(
        renderer.studio_environment_bytes(),
        274_416,
        "all views share the uploaded studio"
    );
    validation(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn studio_ibl_changes_material_without_background_and_restores_legacy_native() {
    pollster::block_on(studio_ibl_changes_material_without_background_and_restores_legacy());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn independent_models_share_one_budget_and_reject_wrong_identity_atomically() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut renderer = StaticSceneRenderer::new(
        &ctx,
        StaticSceneLimits {
            max_draws: 2,
            ..Default::default()
        },
    );
    let mut fixture = Fixture::new();
    fixture.material(pbr());
    let first = fixture.projection.clone();
    fixture.normal([0., 1., 0.]);
    let second = fixture.projection.clone();
    renderer
        .update_models(&[first.clone(), second.clone()], &fixture.source)
        .unwrap();
    assert_eq!(renderer.stats().draws, 2);
    assert_eq!(renderer.stats().geometries, 2);
    let accepted = renderer.stats();
    assert!(
        renderer
            .update_models(
                &[first.clone(), second.clone(), first.clone()],
                &fixture.source
            )
            .is_err()
    );
    assert_eq!(renderer.stats(), accepted);
    let mut wrong = second;
    wrong.draws[0].geometry.model = first.model;
    assert!(
        renderer
            .update_models(&[first, wrong], &fixture.source)
            .is_err()
    );
    assert_eq!(renderer.stats(), accepted);
    validation(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn independent_models_share_one_budget_and_reject_wrong_identity_atomically_native() {
    pollster::block_on(independent_models_share_one_budget_and_reject_wrong_identity_atomically());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn external_hdr_environment_shares_and_swaps_atomically() {
    use render::core::frame_resources::{FrameResourceBudget, FrameResourceLimits};
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    let other = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
    let mut other_view = StaticSceneView::new(&other, StaticViewLimits::default());
    preview(&mut view);
    view.set_preview_light_intensity(0.).unwrap();
    let output = target(&ctx);
    let mut fixture = Fixture::new();
    fixture.material(pbr());
    let legacy = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
    let image =
        PreparedEnvironment::prepare(4, 2, &[[2., 1., 0.5]; 8], Default::default(), &|| false)
            .unwrap();
    let different =
        PreparedEnvironment::prepare(4, 2, &[[0.1, 0.5, 3.]; 8], Default::default(), &|| false)
            .unwrap();
    let settings = StudioEnvironment {
        intensity: 0.3,
        ..Default::default()
    };
    let mut tiny = FrameResourceBudget::new(FrameResourceLimits {
        upload_bytes: image.packed_bytes() - 1,
        ..Default::default()
    });
    assert!(matches!(
        renderer.set_environment_image_with_budget(&mut view, Some((&image, settings)), &mut tiny),
        Err(StaticRenderError::InitializationBudgetExceeded { .. })
    ));
    assert_eq!(view.environment_image_digest(), None);
    assert_eq!(renderer.environment_image_bytes(), 0);
    let mut deferred = FrameResourceBudget::new(FrameResourceLimits {
        upload_bytes: image.packed_bytes(),
        ..Default::default()
    });
    deferred.reserve_dynamic_upload(1).unwrap();
    assert!(
        !renderer
            .set_environment_image_with_budget(&mut view, Some((&image, settings)), &mut deferred)
            .unwrap()
    );
    assert_eq!(view.studio_environment(), None);
    assert_eq!(renderer.environment_image_bytes(), 0);
    let mut budget = FrameResourceBudget::new(FrameResourceLimits {
        upload_bytes: image.packed_bytes(),
        ..Default::default()
    });
    assert!(
        renderer
            .set_environment_image_with_budget(&mut view, Some((&image, settings)), &mut budget)
            .unwrap()
    );
    assert_eq!(
        budget.stats().dynamic_upload_reserved_bytes,
        image.packed_bytes()
    );
    let lit = read_pixels(&ctx, &renderer, &mut view, &output).await;
    different_pixels(
        &legacy,
        &lit,
        "external HDR lights materials with background disabled",
    );
    assert_eq!(pixel(&lit, 0, 0), pixel(&legacy, 0, 0));
    let uploads = renderer.shared_auxiliary_stats().studio_uploads;
    let mut zero = FrameResourceBudget::new(FrameResourceLimits {
        upload_bytes: 0,
        ..Default::default()
    });
    assert!(
        other
            .set_environment_image_with_budget(&mut other_view, Some((&image, settings)), &mut zero)
            .unwrap()
    );
    assert_eq!(other.shared_auxiliary_stats().studio_uploads, uploads);
    assert_eq!(zero.stats().dynamic_upload_reserved_bytes, 0);
    assert!(matches!(
        renderer.set_environment_image(
            &mut view,
            Some((
                &different,
                StudioEnvironment {
                    intensity: f32::NAN,
                    ..settings
                }
            ))
        ),
        Err(StaticRenderError::NonFinite)
    ));
    assert_eq!(view.environment_image_digest(), Some(image.digest()));
    assert_eq!(read_pixels(&ctx, &renderer, &mut view, &output).await, lit);
    // Same settings on switching custom -> builtin must actually replace the texture binding.
    renderer
        .set_studio_environment(&mut view, Some(settings))
        .unwrap();
    assert_eq!(view.environment_image_digest(), None);
    let builtin = read_pixels(&ctx, &renderer, &mut view, &output).await;
    different_pixels(
        &lit,
        &builtin,
        "custom and built-in share uniforms but different textures",
    );
    renderer
        .set_environment_image(&mut view, Some((&different, settings)))
        .unwrap();
    let blue = read_pixels(&ctx, &renderer, &mut view, &output).await;
    different_pixels(&lit, &blue, "source replacement affects IBL");
    renderer.set_environment_image(&mut view, None).unwrap();
    assert_eq!(
        read_pixels(&ctx, &renderer, &mut view, &output).await,
        legacy
    );
    other.set_environment_image(&mut other_view, None).unwrap();
    // Built-in stays renderer-cached; custom images have only view/frame leases and are reclaimable.
    assert!(renderer.clear_unused_environment_images() >= 2);
    assert_eq!(
        renderer.environment_image_bytes(),
        renderer.studio_environment_bytes()
    );
    validation(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn external_hdr_environment_shares_and_swaps_atomically_native() {
    pollster::block_on(external_hdr_environment_shares_and_swaps_atomically());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn identity_free_preview_rig_uses_area_orientation_and_restores_accepted_lights() {
    use cell_3d::light::PunctualLight;
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
    view.set_shading(ShadingSettings {
        mode: ShadingMode::Scene,
        exposure: 1.,
        tone_mapping: false,
    });
    view.set_directional_shadows(Some(DirectionalShadowSettings {
        resolution: 64,
        ..Default::default()
    }))
    .unwrap();
    let output = target(&ctx);
    let mut fixture = Fixture::new();
    fixture.material(pbr());
    let accepted = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
    let rectangle = |reverse: bool| PreviewLight::Rectangle {
        corner: [-1., if reverse { -1. } else { 1. }, 2.],
        u: [2., 0., 0.],
        v: [0., if reverse { 2. } else { -2. }, 0.],
        radiance: [0.6, 0.2, 0.1],
    };
    // The legacy five-sided light-box fits the existing 96-slot camera ABI.
    let five = PreparedPreviewLights::prepare(&vec![rectangle(false); 5]).unwrap();
    assert_eq!(five.packed_light_count(), 80);
    view.set_preview_lights(Some(five));
    let front = read_pixels(&ctx, &renderer, &mut view, &output).await;
    different_pixels(
        &accepted,
        &front,
        "temporary rectangles light the accepted model",
    );
    assert_eq!(
        view.shadow_status(),
        DirectionalShadowStatus::NoDirectionalLight
    );
    view.set_preview_lights(Some(
        PreparedPreviewLights::prepare(&vec![rectangle(true); 5]).unwrap(),
    ));
    let back = read_pixels(&ctx, &renderer, &mut view, &output).await;
    assert_eq!(back, accepted, "one-sided reverse emitters add no light");
    let directional = PreviewLight::Punctual {
        light: PunctualLight::Directional {
            color_linear: [1.; 3],
            illuminance_lux: 2.,
        },
        world: Affine3d::IDENTITY,
    };
    view.set_preview_lights(Some(
        PreparedPreviewLights::prepare(&[directional]).unwrap(),
    ));
    let lit = read_pixels(&ctx, &renderer, &mut view, &output).await;
    different_pixels(
        &accepted,
        &lit,
        "preview directional uses shared shading and shadow",
    );
    assert!(matches!(
        view.shadow_status(),
        DirectionalShadowStatus::Active { resolution: 64 }
    ));
    assert!(
        PreparedPreviewLights::prepare(&[PreviewLight::Punctual {
            light: PunctualLight::Directional {
                color_linear: [1.; 3],
                illuminance_lux: 1.
            },
            world: Affine3d::from_columns([[1., 0., 0.], [0., 1., 0.], [0.; 3], [0.; 3]]),
        }])
        .is_err()
    );
    assert_eq!(read_pixels(&ctx, &renderer, &mut view, &output).await, lit);
    view.set_preview_lights(None);
    assert_eq!(
        read_pixels(&ctx, &renderer, &mut view, &output).await,
        accepted
    );
    validation(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn identity_free_preview_rig_uses_area_orientation_and_restores_accepted_lights_native() {
    pollster::block_on(
        identity_free_preview_rig_uses_area_orientation_and_restores_accepted_lights(),
    );
}

async fn fitted_preview_preserves_camera_aspect_and_display_background_coverage() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut renderer = StaticSceneRenderer::new(&ctx, Default::default());
    let mut view = StaticSceneView::new(&renderer, Default::default());
    let fixture = Fixture::new();
    renderer
        .update_model(&fixture.projection, &fixture.source)
        .unwrap();
    let output = UiMeshRenderer::new_with_format(&ctx, FORMAT)
        .external_images_mut()
        .create_target(ExternalImageId::new(), 64, 96, FORMAT)
        .unwrap();
    view.set_preview_display(PreviewDisplay {
        content_size: Some((256, 256)),
        background: Some(PreviewBackground::Transparent),
        grounded_environment: None,
        display_profile: Default::default(),
    })
    .unwrap();
    let transparent =
        read_pixels_with_camera(&ctx, &renderer, &mut view, &output, camera(), [0.; 4]).await;
    let pixel =
        |data: &[u8], x: usize, y: usize| data[(y * 64 + x) * 4..(y * 64 + x + 1) * 4].to_vec();
    assert_eq!(pixel(&transparent, 0, 0)[3], 255, "fitted margin is opaque");
    assert_eq!(
        pixel(&transparent, 0, 16),
        [0, 0, 0, 0],
        "empty transparent content"
    );
    assert_eq!(
        pixel(&transparent, 32, 48)[3],
        255,
        "triangle still covers the centered fitted view"
    );
    view.set_preview_display(PreviewDisplay {
        content_size: Some((256, 256)),
        background: Some(PreviewBackground::Opaque([1.; 3])),
        grounded_environment: None,
        display_profile: Default::default(),
    })
    .unwrap();
    let white =
        read_pixels_with_camera(&ctx, &renderer, &mut view, &output, camera(), [0.; 4]).await;
    assert_eq!(pixel(&white, 0, 16), [255; 4]);
    assert_eq!(
        pixel(&white, 0, 0),
        pixel(&transparent, 0, 0),
        "margin is independent of content background"
    );
    assert_eq!(pixel(&white, 32, 48), pixel(&transparent, 32, 48));
    assert!(white.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
    assert!(
        view.set_preview_display(PreviewDisplay {
            content_size: Some((0, 256)),
            ..Default::default()
        })
        .is_err()
    );
    assert_eq!(
        read_pixels_with_camera(&ctx, &renderer, &mut view, &output, camera(), [0.; 4]).await,
        white
    );
    validation(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn fitted_preview_preserves_camera_aspect_and_display_background_coverage_native() {
    pollster::block_on(fitted_preview_preserves_camera_aspect_and_display_background_coverage());
}

#[cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
#[test]
fn frozen_camera_matches_raster_and_trace_primary_visibility_native() {
    use render::core::{
        frame_resources::FrameResourceBudget,
        gpu_work::{GpuWorkPriority, GpuWorkScheduler},
    };
    use render::pathtrace::{CameraSnapshot, input::*, job::RenderJob, prepare};
    use std::time::{Duration, Instant};
    pollster::block_on(async {
        let ctx = context().await;
        let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
        let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
        let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
        let output = target(&ctx);
        let mut fixture = Fixture::new();
        let world_origin = [1e12, -2e12, 3e12];
        fixture.projection.draws[0].world =
            Affine3d::from_columns([[1., 0., 0.], [0., 1., 0.], [0., 0., 1.], world_origin]);
        fixture.projection.bounds = None;
        renderer
            .update_model(&fixture.projection, &fixture.source)
            .unwrap();
        let mut world = IDENTITY;
        world[3] = [world_origin[0], world_origin[1], world_origin[2], 1.];
        let scene = TraceScene {
            meshes: vec![TraceMesh {
                name: "same triangle".into(),
                geometry: DecodedPrimitive {
                    positions: vec![[-0.8, -0.8, 0.5], [0.8, -0.8, 0.5], [0., 0.8, 0.5]],
                    indices: vec![0, 1, 2],
                    normals: None,
                    tangents: None,
                    texcoords: vec![],
                    colors: None,
                    joints: None,
                    weights: None,
                },
            }],
            instances: vec![TraceInstance {
                mesh: 0,
                material: 0,
                world,
            }],
            materials: vec![TraceMaterial::default()],
            ..Default::default()
        };
        let prepared = Arc::new(prepare::prepare(&scene).unwrap());
        let origin = prepared.origin();
        let position = std::array::from_fn(|i| {
            ((world_origin[i] - origin[i]) + if i == 2 { 3. } else { 0. }) as f32
        });
        let target_position = std::array::from_fn(|i| (world_origin[i] - origin[i]) as f32);
        let base = TraceCamera {
            position,
            target: target_position,
            fov_y: 60.,
            aspect_ratio: Some(1.5),
            ..Default::default()
        };
        let domain = ctx.device_resources().clone();
        let admission = domain
            .shared(GpuWorkScheduler::default)
            .register(GpuWorkPriority::Background);
        let initialization_started = Instant::now();
        let mut job =
            RenderJob::new(domain.clone(), prepared.clone(), base, EDGE, EDGE, 4).unwrap();
        let initialization_elapsed = initialization_started.elapsed();
        for (camera_index, camera) in [
            base,
            TraceCamera {
                projection: TraceProjection::Orthographic { half_height: 1.5 },
                ..base
            },
            TraceCamera {
                far: Some(2.),
                ..base
            },
            TraceCamera {
                near: 2.7,
                far: Some(10.),
                ..base
            },
        ]
        .into_iter()
        .enumerate()
        {
            let snapshot =
                CameraSnapshot::new(camera, origin, prepared.bounds(), (EDGE, EDGE)).unwrap();
            job.set_view(
                snapshot.trace_camera(),
                render::pathtrace::tracer::TraceSettings {
                    background_mode: 4,
                    ..Default::default()
                },
                snapshot.output_size(),
            );
            let started = Instant::now();
            let deadline = started + Duration::from_secs(20);
            let mut max_stage_times = [Duration::ZERO; 4];
            let mut submissions = 0;
            let mut last_submission = None;
            let completions = Arc::new(std::sync::Mutex::new([None::<(usize, Duration)>; 8]));
            while !job.is_complete() {
                assert!(
                    Instant::now() < deadline,
                    "camera trace job timed out: case={camera_index}, camera={camera:?}, \
                     elapsed={:?}, initialization={initialization_elapsed:?}, \
                     completed_spp={}, image_spp={:?}, pending={}, needs_encode={}, \
                     uploads={:?}, submissions={submissions}, callbacks(last 8 slots; batch, elapsed)={:?}, \
                     max_stage_times(poll, retire, encode, submit)={max_stage_times:?}, \
                     last_submission(elapsed, completed_spp, uploads)={last_submission:?}",
                    started.elapsed(),
                    job.completed_spp(),
                    job.image.as_ref().map(|image| image.min_spp()),
                    job.pending(),
                    job.needs_encode(),
                    job.tracer.preparation_progress(),
                    completions.lock().unwrap(),
                );
                let stage_started = Instant::now();
                domain.device().poll(wgpu::PollType::Poll).unwrap();
                max_stage_times[0] = max_stage_times[0].max(stage_started.elapsed());
                let stage_started = Instant::now();
                job.retire_completed().unwrap();
                max_stage_times[1] = max_stage_times[1].max(stage_started.elapsed());
                if job.needs_encode() {
                    if let Some(permit) = admission.try_acquire() {
                        let stage_started = Instant::now();
                        let mut encoder =
                            domain.device().create_command_encoder(&Default::default());
                        let mut pins = domain.new_frame().unwrap();
                        let batch = job
                            .encode_next(
                                &mut encoder,
                                &mut pins,
                                &mut FrameResourceBudget::default(),
                            )
                            .unwrap();
                        max_stage_times[2] = max_stage_times[2].max(stage_started.elapsed());
                        if let Some(batch) = batch {
                            let stage_started = Instant::now();
                            domain.submit_tracked(encoder.finish(), pins).unwrap();
                            submissions += 1;
                            last_submission = Some((
                                started.elapsed(),
                                job.completed_spp(),
                                job.tracer.preparation_progress(),
                            ));
                            let complete = batch.into_completion();
                            let completions = completions.clone();
                            let submission = submissions;
                            domain.queue().on_submitted_work_done(move || {
                                complete();
                                drop(permit);
                                // Record after the original receipt and permit release sequence.
                                let mut completions = completions.lock().unwrap();
                                let slot = (submission - 1) % completions.len();
                                completions[slot] = Some((submission, started.elapsed()));
                            });
                            max_stage_times[3] = max_stage_times[3].max(stage_started.elapsed());
                        }
                    }
                } else {
                    admission.withdraw();
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            admission.withdraw();
            let raster = read_pixels_with_camera(
                &ctx,
                &renderer,
                &mut view,
                &output,
                snapshot.raster_camera(),
                [0.; 4],
            )
            .await;
            let trace = job.image.as_ref().unwrap();
            let disagreement = raster
                .as_chunks::<4>()
                .0
                .iter()
                .zip(&trace.pixels)
                .filter(|(a, b)| (a[3] >= 128) != (b[3] >= 0.5))
                .count();
            assert!(
                disagreement < 50,
                "{camera:?}: {disagreement} coverage pixels disagree"
            );
            let coverage = raster
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[3] > 0)
                .count();
            eprintln!(
                "shared camera {:?}, clip {}..{:?}: raster coverage {coverage}, disagreements {disagreement}",
                camera.projection,
                snapshot.trace_camera().near,
                snapshot.trace_camera().far
            );
            if camera.near > 2.5 || camera.far.is_some() {
                assert_eq!(coverage, 0);
            } else {
                assert!(coverage > 300);
            }
        }
        validation(scope).await;
    });
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn shared_display_profile_maps_raster_emission_and_preserves_alpha_without_reprepare_native() {
    use cell_3d::render_recipe::RecipeDisplayProfile;
    pollster::block_on(async {
        let ctx = context().await;
        let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
        let mut renderer = StaticSceneRenderer::new(&ctx, Default::default());
        let mut view = StaticSceneView::new(&renderer, Default::default());
        let mut fixture = Fixture::new();
        let emission = [2., 0.18, 0.01];
        let mut material = pbr();
        material.alpha = AlphaMode::Blend;
        if let MaterialModel::Pbr {
            base_color,
            metallic,
            emissive,
            ..
        } = &mut material.model
        {
            *base_color = [0., 0., 0., 0.5];
            *metallic = 1.;
            *emissive = emission;
        }
        fixture.material(material);
        renderer
            .update_model(&fixture.projection, &fixture.source)
            .unwrap();
        let reads = fixture.source.reads.get();
        let stats = renderer.stats();
        let output = target(&ctx);
        let encode = |v: f32| {
            if v <= 0.0031308 {
                12.92 * v
            } else {
                1.055 * v.powf(1. / 2.4) - 0.055
            }
        };
        for &profile in RecipeDisplayProfile::ALL {
            view.set_preview_display(PreviewDisplay {
                display_profile: profile,
                background: Some(PreviewBackground::Transparent),
                ..Default::default()
            })
            .unwrap();
            for ev in [-20., 0., 20.] {
                let gain = render::display::exposure_gain(ev).unwrap();
                view.set_shading(ShadingSettings {
                    mode: ShadingMode::MaterialPreview,
                    exposure: gain,
                    tone_mapping: true,
                });
                let bytes =
                    read_pixels_with_camera(&ctx, &renderer, &mut view, &output, camera(), [0.; 4])
                        .await;
                let pixel = &bytes[(32 * 64 + 32) * 4..(32 * 64 + 33) * 4];
                assert_eq!(pixel[3], 128);
                for c in 0..3 {
                    let expected = (encode(
                        render::display::map_channel(emission[c] as f32 * gain, profile) * 0.5,
                    ) * 255.
                        + 0.5) as i32;
                    assert!(
                        (i32::from(pixel[c]) - expected).abs() <= 2,
                        "raster {profile:?}/{ev}/c{c}: {pixel:?} != {expected}"
                    );
                }
                assert_eq!(
                    fixture.source.reads.get(),
                    reads,
                    "display policy must not read author blocks again"
                );
                assert_eq!(
                    renderer.stats(),
                    stats,
                    "display policy must not reprepare source geometry/materials"
                );
            }
        }
        validation(scope).await;
    });
}

async fn raster_scalar_ior_specular_and_clearcoat_direct_and_ibl() {
    use cell_3d::light::PunctualLight;
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
    view.set_shading(ShadingSettings {
        mode: ShadingMode::Scene,
        exposure: 1.,
        tone_mapping: false,
    });
    // The existing triangle has N=V=+Z. Identity transforms the directional
    // light's local -Z into -Z, so L=+Z and H=N. A black nonmetal base removes
    // diffuse/ambient masking: at r=.4 and F0=.04 the direct linear signal is
    // .25 * .04 /(4*pi*.4^4) ~= .0311, versus exactly zero at spec weight0.
    view.set_preview_lights(Some(
        PreparedPreviewLights::prepare(&[PreviewLight::Punctual {
            light: PunctualLight::Directional {
                color_linear: [1.; 3],
                illuminance_lux: 0.25,
            },
            world: Affine3d::IDENTITY,
        }])
        .unwrap(),
    ));
    let output = target(&ctx);
    let mut fixture = Fixture::new();
    let mut material = pbr();
    if let MaterialModel::Pbr {
        base_color,
        metallic,
        roughness,
        ..
    } = &mut material.model
    {
        *base_color = [0., 0., 0., 1.];
        *metallic = 0.;
        *roughness = 0.4;
    }
    fixture.material(material.clone());
    let neutral = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
    assert!(
        pixel(&neutral, 32, 32)[0] > 20,
        "aligned black dielectric must show specular, not empty geometry"
    );
    let mut changed = material.clone();
    if let MaterialModel::Pbr { extensions, .. } = &mut changed.model {
        extensions.specular_weight = 0.;
    }
    fixture.material(changed.clone());
    let no_spec = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
    different_pixels(
        &neutral,
        &no_spec,
        "raster specular weight on isolated black dielectric",
    );
    let mut higher_ior = material.clone();
    if let MaterialModel::Pbr { extensions, .. } = &mut higher_ior.model {
        extensions.ior = 2.;
    }
    fixture.material(higher_ior);
    let ior = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
    different_pixels(&neutral, &ior, "isolated base IOR");
    let mut colored = material.clone();
    if let MaterialModel::Pbr { extensions, .. } = &mut colored.model {
        extensions.specular_color = [4., 0.25, 0.1];
    }
    fixture.material(colored);
    let color = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
    different_pixels(&neutral, &color, "isolated colored specular F0");

    // Independent coating probes start with black diffuse and base specular0;
    // the visible lobe is exclusively the coat, so base/tint cannot hide weight,
    // roughness or IOR. Each comparison changes one coating field only.
    let mut coat = changed;
    if let MaterialModel::Pbr { extensions, .. } = &mut coat.model {
        extensions.clearcoat = PbrClearcoat {
            weight: 1.,
            roughness: 0.4,
            ior: 1.5,
            tint: [1.; 3],
        };
    }
    fixture.material(coat.clone());
    let coating = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
    different_pixels(&no_spec, &coating, "isolated coat weight");
    if let MaterialModel::Pbr { extensions, .. } = &mut coat.model {
        extensions.clearcoat.roughness = 0.8;
    }
    fixture.material(coat.clone());
    let rough = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
    different_pixels(&coating, &rough, "isolated coat roughness");
    if let MaterialModel::Pbr { extensions, .. } = &mut coat.model {
        extensions.clearcoat.roughness = 0.;
    }
    fixture.material(coat.clone());
    let smooth = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
    different_pixels(
        &coating,
        &smooth,
        "smooth finite-alpha coat versus rough coat",
    );
    if let MaterialModel::Pbr { extensions, .. } = &mut coat.model {
        extensions.clearcoat.roughness = 0.4;
        extensions.clearcoat.ior = 1.;
    }
    fixture.material(coat.clone());
    let matched = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
    same_pixels(
        &no_spec,
        &matched,
        "matched coat IOR eliminates its reflection",
        0,
    );
    different_pixels(&coating, &matched, "isolated coat IOR");

    // Tint affects the covered substrate, not the white coating reflection.
    // Matched IOR isolates the per-pass tint^2 factor on a white Lambert base.
    if let MaterialModel::Pbr { base_color, .. } = &mut coat.model {
        *base_color = [1.; 4];
    }
    fixture.material(coat.clone());
    let untinted = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
    if let MaterialModel::Pbr { extensions, .. } = &mut coat.model {
        extensions.clearcoat.tint = [0.6, 0.8, 1.];
    }
    fixture.material(coat);
    let tinted = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
    different_pixels(&untinted, &tinted, "isolated covered diffuse coat tint");
    assert_eq!(
        pixel(&untinted, 32, 32)[2],
        pixel(&tinted, 32, 32)[2],
        "unchanged blue tint1 channel"
    );

    let mut disabled = material.clone();
    if let MaterialModel::Pbr { extensions, .. } = &mut disabled.model {
        extensions.clearcoat = PbrClearcoat {
            weight: 0.,
            roughness: 0.8,
            ior: 2.,
            tint: [0.6, 0.8, 1.],
        };
    }
    fixture.material(disabled);
    let disabled = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
    same_pixels(
        &neutral,
        &disabled,
        "disabled coat retains original base pixels",
        0,
    );

    // No direct light remains. Black base/specular0 is exactly black; an IOR2
    // rough coating is visible against the existing studio's nonzero radiance.
    view.set_preview_lights(Some(PreparedPreviewLights::prepare(&[]).unwrap()));
    renderer
        .set_studio_environment(
            &mut view,
            Some(StudioEnvironment {
                intensity: 1.,
                ..Default::default()
            }),
        )
        .unwrap();
    let mut black = material;
    if let MaterialModel::Pbr { extensions, .. } = &mut black.model {
        extensions.specular_weight = 0.;
    }
    fixture.material(black.clone());
    let black_ibl = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
    if let MaterialModel::Pbr { extensions, .. } = &mut black.model {
        extensions.clearcoat = PbrClearcoat {
            weight: 1.,
            roughness: 0.3,
            ior: 2.,
            tint: [1.; 3],
        };
    }
    fixture.material(black);
    let coated_ibl = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
    different_pixels(
        &black_ibl,
        &coated_ibl,
        "isolated coat shared IBL without direct lights",
    );
    assert_eq!(renderer.stats().geometry_upload_bytes, 0);
    validation(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires actual GPU; scalar raster extension acceptance"]
fn raster_scalar_ior_specular_and_clearcoat_direct_and_ibl_native() {
    pollster::block_on(raster_scalar_ior_specular_and_clearcoat_direct_and_ibl());
}

async fn raster_specular_maps_use_alpha_linear_and_rgb_srgb_and_preserve_geometry() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
    preview(&mut view);
    let output = target(&ctx);
    let mut fixture = Fixture::new();
    let mut material = pbr();
    if let MaterialModel::Pbr { metallic, .. } = &mut material.model {
        *metallic = 0.;
    }
    let mut no_spec = material.clone();
    if let MaterialModel::Pbr { extensions, .. } = &mut no_spec.model {
        extensions.specular_weight = 0.;
    }
    fixture.material(no_spec);
    let zero = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
    let weight = fixture.solid([255, 255, 255, 0]);
    let mut mapped = material.clone();
    mapped.textures.push(binding(
        TextureUsage::SpecularWeight,
        weight,
        3,
        identity_uv(),
    ));
    fixture.material(mapped);
    let alpha_zero = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
    same_pixels(&zero, &alpha_zero, "specular weight uses alpha, not RGB", 0);
    let texel = [128u8, 192, 64, 0];
    let color = fixture.solid(texel);
    let mut mapped = material.clone();
    mapped.textures.push(binding(
        TextureUsage::SpecularColor,
        color,
        2,
        identity_uv(),
    ));
    fixture.material(mapped);
    let colored = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
    if let MaterialModel::Pbr { extensions, .. } = &mut material.model {
        extensions.specular_color = [srgb(texel[0]), srgb(texel[1]), srgb(texel[2])];
    }
    fixture.material(material);
    let scalar = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
    same_pixels(
        &scalar,
        &colored,
        "specular color samples sRGB RGB independently of alpha",
        2,
    );
    assert_eq!(renderer.stats().geometry_upload_bytes, 0);
    validation(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires actual GPU; two additional specular map acceptance"]
fn raster_specular_maps_use_alpha_linear_and_rgb_srgb_and_preserve_geometry_native() {
    pollster::block_on(raster_specular_maps_use_alpha_linear_and_rgb_srgb_and_preserve_geometry());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires actual GPU; matched dielectric IOR grazing reflection regression"]
fn raster_matched_ior_has_no_grazing_ibl_reflection_native() {
    pollster::block_on(async {
        let ctx = context().await;
        let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
        let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
        let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
        view.set_shading(ShadingSettings {
            mode: ShadingMode::Scene,
            exposure: 1.,
            tone_mapping: false,
        });
        view.set_preview_lights(Some(PreparedPreviewLights::prepare(&[]).unwrap()));
        renderer
            .set_studio_environment(
                &mut view,
                Some(StudioEnvironment {
                    intensity: 1.,
                    background: false,
                    ..Default::default()
                }),
            )
            .unwrap();
        let output = target(&ctx);
        let mut fixture = Fixture::new();
        // Orthographic V=+Z, NdotV=.2. The old F90=1 split-sum term produces a
        // visible grazing lobe despite F0=0; IOR1 must remove that interface.
        fixture.normal([0.96f32.sqrt(), 0., 0.2]);
        let mut material = pbr();
        if let MaterialModel::Pbr {
            base_color,
            metallic,
            roughness,
            extensions,
            ..
        } = &mut material.model
        {
            *base_color = [0., 0., 0., 1.];
            *metallic = 0.;
            *roughness = 0.3;
            extensions.ior = 1.;
        }
        fixture.material(material);
        let image = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
        assert!(
            image
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[..3] == [0, 0, 0]),
            "matched IOR with black nonmetal substrate and no emission must have no IBL reflection; center {:?}",
            pixel(&image, 32, 32)
        );
        validation(scope).await;
    });
}

#[path = "support/raster_anisotropy.rs"]
mod raster_anisotropy;
