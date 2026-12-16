//! Real GPU acceptance for the Gaussian producer and Cell's shared linear/depth pass.
//! These tests use synthetic data, never a network model or a window.
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

use cell_3d::{asset::*, projection::*};
use cell_graphics::paint_image::ExternalImageId;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use db::BlobId;
use gaussian_splatting::{
    data::Gaussian,
    splat::{PreparedSplats, SplatRenderer, SplatSettings},
};
use math::core::Affine3d;
use render::{RenderContext, UiMeshRenderer, three_d::*, ui::external_image::ExternalImageTarget};
use std::{
    sync::{Arc, Mutex},
    task::{Poll, Waker},
};

const SIZE: u32 = 64;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const CENTER: usize = 32;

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
        .expect("Gaussian acceptance requires a real GPU adapter");
    #[cfg(target_arch = "wasm32")]
    wasm_bindgen_test::console_log!("Gaussian acceptance GPU: {:?}", adapter.get_info());
    #[cfg(not(target_arch = "wasm32"))]
    eprintln!("Gaussian acceptance GPU: {:?}", adapter.get_info());
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        })
        .await
        .expect("Gaussian acceptance requires a real GPU device");
    RenderContext::new(instance, device, queue, None, None)
}

struct EmptySource;

impl SceneRenderSource for EmptySource {
    fn resolve(&self, _: &AssetRef) -> Option<ResourceVersion> {
        None
    }
    fn model(&self, _: ResourceVersion) -> Option<&ModelAsset> {
        None
    }
    fn material(&self, _: ResourceVersion) -> Option<&MaterialAsset> {
        None
    }
    fn texture(&self, _: ResourceVersion) -> Option<&TextureAsset> {
        None
    }
    fn block(&self, _: &DataBlock) -> Option<&[u8]> {
        None
    }
}

struct Rig {
    ctx: RenderContext<'static>,
    renderer: StaticSceneRenderer,
    view: StaticSceneView,
    target: Arc<ExternalImageTarget>,
}

impl Rig {
    async fn new() -> Self {
        let ctx = context().await;
        let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
        renderer
            .update(&SceneProjection::default(), &EmptySource)
            .unwrap();
        let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
        view.set_shading(ShadingSettings {
            mode: ShadingMode::BaseColor,
            exposure: 1.0,
            tone_mapping: false,
        });
        let mut ui = UiMeshRenderer::new_with_format(&ctx, FORMAT);
        let target = ui
            .external_images_mut()
            .create_target(ExternalImageId::new(), SIZE, SIZE, FORMAT)
            .unwrap();
        Self {
            ctx,
            renderer,
            view,
            target,
        }
    }

    fn encode(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        splats: &SplatRenderer,
        prepared: &PreparedSplats,
        camera: StaticCamera,
    ) -> Snapshot {
        self.renderer
            .encode_with_linear_overlay(
                &mut self.view,
                encoder,
                render::three_d::StaticSceneFrame {
                    target: &self.target,
                    camera,
                    clear: [0.0, 0.0, 0.0, 1.0],
                },
                None,
                |pass| splats.draw(pass, prepared),
            )
            .unwrap();
        Snapshot {
            display: copy(&self.ctx, encoder, self.target.texture(), 4),
            linear: copy(&self.ctx, encoder, self.view.linear_color().unwrap(), 8),
        }
    }
}

/// Aligns the world origin exactly with pixel (32, 32), not the gap between pixels.
/// The reverse view turns 180 degrees around Y and maps WebGPU depth to 1 - z.
fn camera(reverse: bool, offset_x: f32) -> StaticCamera {
    let pixel_shift = 1.0 / SIZE as f32;
    let direction = if reverse { -1.0 } else { 1.0 };
    StaticCamera {
        view_projection: [
            [direction, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, direction, 0.0],
            [
                pixel_shift + offset_x,
                -pixel_shift,
                if reverse { 1.0 } else { 0.0 },
                1.0,
            ],
        ],
        origin: [0.0; 3],
        forward: [0.0, 0.0, f64::from(direction)],
    }
}

fn settings() -> SplatSettings {
    // Disable compensation to give the center pixel an exact input opacity.
    // Covariance still includes the renderer's bounded pixel reconstruction filter.
    SplatSettings {
        mip_filter: false,
        opacity: 1.0,
        scale: 1.0,
    }
}

fn gaussian(depth: f32, scale: [f32; 3], color: [f32; 4]) -> Gaussian {
    Gaussian {
        position: [0.0, 0.0, depth],
        scale,
        rotation: [0.0, 0.0, 0.0, 1.0],
        color,
    }
}

fn overlapping(scale: f32) -> [Gaussian; 2] {
    [
        gaussian(0.25, [scale; 3], [1.0, 0.0, 0.0, 0.5]),
        gaussian(0.75, [scale; 3], [0.0, 0.0, 1.0, 0.5]),
    ]
}

fn copy(
    ctx: &RenderContext<'_>,
    encoder: &mut wgpu::CommandEncoder,
    texture: &wgpu::Texture,
    bytes_per_pixel: u32,
) -> wgpu::Buffer {
    let buffer = ctx.device().create_buffer(&wgpu::BufferDescriptor {
        label: Some("Gaussian acceptance pixel snapshot"),
        size: u64::from(SIZE * SIZE * bytes_per_pixel),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(SIZE * bytes_per_pixel),
                rows_per_image: Some(SIZE),
            },
        },
        wgpu::Extent3d {
            width: SIZE,
            height: SIZE,
            depth_or_array_layers: 1,
        },
    );
    buffer
}

async fn read(ctx: &RenderContext<'_>, buffer: wgpu::Buffer) -> Vec<u8> {
    type MapState = (Option<Result<(), wgpu::BufferAsyncError>>, Option<Waker>);
    let state = Arc::new(Mutex::new(MapState::default()));
    let callback_state = Arc::clone(&state);
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            let wake = {
                let mut state = callback_state.lock().unwrap();
                state.0 = Some(result);
                state.1.take()
            };
            if let Some(waker) = wake {
                waker.wake();
            }
        });
    #[cfg(not(target_arch = "wasm32"))]
    ctx.device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(10)),
        })
        .expect("Gaussian GPU readback timed out");
    #[cfg(target_arch = "wasm32")]
    let _ = ctx;
    std::future::poll_fn(|cx| {
        let mut state = state.lock().unwrap();
        if let Some(result) = state.0.take() {
            Poll::Ready(result)
        } else {
            state.1 = Some(cx.waker().clone());
            Poll::Pending
        }
    })
    .await
    .expect("Gaussian GPU map failed");
    let bytes = buffer
        .slice(..)
        .get_mapped_range()
        .expect("GPU readback range must be mapped")
        .to_vec();
    buffer.unmap();
    bytes
}

struct Snapshot {
    display: wgpu::Buffer,
    linear: wgpu::Buffer,
}

struct Pixels {
    display: Vec<u8>,
    linear: Vec<f32>,
}

impl Snapshot {
    async fn read(self, ctx: &RenderContext<'_>) -> Pixels {
        let display = read(ctx, self.display).await;
        let half_bytes = read(ctx, self.linear).await;
        let linear = half_bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|bytes| half(u16::from_le_bytes([bytes[0], bytes[1]])))
            .collect();
        Pixels { display, linear }
    }
}

fn half(value: u16) -> f32 {
    let sign = if value & 0x8000 == 0 { 1.0 } else { -1.0 };
    let exponent = i32::from((value >> 10) & 31);
    let mantissa = f32::from(value & 1023);
    match exponent {
        0 => sign * mantissa * 2.0_f32.powi(-24),
        31 if mantissa == 0.0 => sign * f32::INFINITY,
        31 => f32::NAN,
        _ => sign * (1.0 + mantissa / 1024.0) * 2.0_f32.powi(exponent - 15),
    }
}

impl Pixels {
    fn linear_at(&self, x: usize, y: usize) -> [f32; 4] {
        let offset = (y * SIZE as usize + x) * 4;
        self.linear[offset..offset + 4].try_into().unwrap()
    }

    fn expect_linear(&self, x: usize, y: usize, expected: [f32; 4]) {
        let actual = self.linear_at(x, y);
        assert!(
            actual
                .iter()
                .zip(expected)
                .all(|(a, b)| a.is_finite() && (a - b).abs() <= 0.008),
            "linear pixel ({x}, {y}): {actual:?}, expected {expected:?}"
        );
    }

    fn expect_display(&self, x: usize, y: usize, expected: [u8; 4]) {
        let offset = (y * SIZE as usize + x) * 4;
        let actual = &self.display[offset..offset + 4];
        assert!(
            actual
                .iter()
                .zip(expected)
                .all(|(&a, b)| a.abs_diff(b) <= 4),
            "display pixel ({x}, {y}): {actual:?}, expected {expected:?}"
        );
    }

    /// Screen-space second moments from actual linear red-channel pixel energy.
    fn moments(&self) -> [f64; 3] {
        let mut mass = 0.0;
        let mut center = [0.0; 2];
        for y in 0..SIZE as usize {
            for x in 0..SIZE as usize {
                let weight = f64::from(self.linear_at(x, y)[0]);
                assert!(weight.is_finite() && weight >= 0.0);
                mass += weight;
                center[0] += x as f64 * weight;
                center[1] += y as f64 * weight;
            }
        }
        assert!(mass > 1.0, "Gaussian has no measurable pixel footprint");
        center = center.map(|value| value / mass);
        let mut moments = [0.0; 3];
        for y in 0..SIZE as usize {
            for x in 0..SIZE as usize {
                let weight = f64::from(self.linear_at(x, y)[0]);
                let dx = x as f64 - center[0];
                let dy = y as f64 - center[1];
                moments[0] += weight * dx * dx;
                moments[1] += weight * dx * dy;
                moments[2] += weight * dy * dy;
            }
        }
        moments.map(|value| value / mass)
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn anisotropic_covariance_rotates_the_actual_pixel_footprint() {
    let mut rig = Rig::new().await;
    let scope = rig
        .ctx
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let horizontal = gaussian(0.5, [0.24, 0.035, 0.02], [1.0, 1.0, 1.0, 0.8]);
    let mut diagonal = horizontal;
    let half_angle = std::f32::consts::FRAC_PI_8;
    diagonal.rotation = [0.0, 0.0, half_angle.sin(), half_angle.cos()];
    let mut straight = SplatRenderer::new(&rig.ctx, &[horizontal]).unwrap();
    let mut rotated = SplatRenderer::new(&rig.ctx, &[diagonal]).unwrap();
    let camera = camera(false, 0.0);
    let a = straight.prepare(camera, (SIZE, SIZE), settings()).unwrap();
    let b = rotated.prepare(camera, (SIZE, SIZE), settings()).unwrap();
    let mut encoder = rig.ctx.device().create_command_encoder(&Default::default());
    let a = rig.encode(&mut encoder, &straight, &a, camera);
    let b = rig.encode(&mut encoder, &rotated, &b, camera);
    rig.ctx.queue().submit(Some(encoder.finish()));
    let a = a.read(&rig.ctx).await;
    let b = b.read(&rig.ctx).await;
    a.expect_linear(CENTER, CENTER, [0.8, 0.8, 0.8, 1.0]);
    b.expect_linear(CENTER, CENTER, [0.8, 0.8, 0.8, 1.0]);
    let [xx, xy, yy] = a.moments();
    assert!(
        xx > 15.0 * yy && xy.abs() < 0.1,
        "axis-aligned moments: {xx}, {xy}, {yy}"
    );
    let [xx, xy, yy] = b.moments();
    assert!(
        (xx - yy).abs() < 0.15 * xx,
        "45-degree moments: {xx}, {xy}, {yy}"
    );
    // Framebuffer Y points down, so a positive world-space XY rotation has negative XY moment.
    assert!(
        xy < -0.8 * (xx * yy).sqrt(),
        "rotation was lost or inverted: {xx}, {xy}, {yy}"
    );
    assert!(
        b.linear_at(42, 22)[0] > 0.1,
        "rotated major axis has no footprint"
    );
    assert!(
        b.linear_at(42, 42)[0] < 0.001,
        "rotated minor axis is incorrectly circular"
    );
    let error = scope.pop().await;
    assert!(error.is_none(), "Gaussian GPU validation error: {error:?}");
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn overlapping_gaussians_blend_in_linear_depth_order_in_both_directions() {
    let mut rig = Rig::new().await;
    let scope = rig
        .ctx
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let mut splats = SplatRenderer::new(&rig.ctx, &overlapping(0.2)).unwrap();
    let front = camera(false, 0.0);
    let reverse = camera(true, 0.0);
    let a = splats.prepare(front, (SIZE, SIZE), settings()).unwrap();
    let b = splats.prepare(reverse, (SIZE, SIZE), settings()).unwrap();
    let mut encoder = rig.ctx.device().create_command_encoder(&Default::default());
    let a = rig.encode(&mut encoder, &splats, &a, front);
    let b = rig.encode(&mut encoder, &splats, &b, reverse);
    rig.ctx.queue().submit(Some(encoder.finish()));
    let a = a.read(&rig.ctx).await;
    let b = b.read(&rig.ctx).await;
    // Far blue then near red: 0.5 red + (1 - 0.5) * 0.5 blue.
    a.expect_linear(CENTER, CENTER, [0.5, 0.0, 0.25, 1.0]);
    b.expect_linear(CENTER, CENTER, [0.25, 0.0, 0.5, 1.0]);
    a.expect_display(CENTER, CENTER, [188, 0, 137, 255]);
    b.expect_display(CENTER, CENTER, [137, 0, 188, 255]);
    let error = scope.pop().await;
    assert!(error.is_none(), "Gaussian GPU validation error: {error:?}");
}

fn local(name: &str) -> LocalId {
    LocalId::new(name).unwrap()
}

struct MeshSource {
    model_version: ResourceVersion,
    material_version: ResourceVersion,
    model: ModelAsset,
    material: MaterialAsset,
    bytes: Vec<u8>,
}

impl SceneRenderSource for MeshSource {
    fn resolve(&self, reference: &AssetRef) -> Option<ResourceVersion> {
        [self.model_version, self.material_version]
            .into_iter()
            .find(|version| {
                version.asset == reference.asset
                    && reference
                        .revision
                        .is_none_or(|revision| revision == version.revision)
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
        (block == &self.model.blocks[0]).then_some(self.bytes.as_slice())
    }
}

fn red_mesh() -> (MeshSource, SceneProjection) {
    let mut ids = SequenceIdGenerator::new(8_100_000);
    let model_version = ResourceVersion {
        asset: ids.generate(),
        revision: ids.generate(),
    };
    let material_version = ResourceVersion {
        asset: ids.generate(),
        revision: ids.generate(),
    };
    let mut bytes: Vec<_> = [-0.8_f32, -0.8, 0.0, 0.8, -0.8, 0.0, 0.0, 0.8, 0.0]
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
            name: "Opaque depth fixture".into(),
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
                    // The binary f32 vertices extend slightly beyond +/-0.8_f64.
                    min: [-1.0, -1.0, 0.0],
                    max: [1.0, 1.0, 0.0],
                },
            }],
        }],
        material_slots: vec![],
        thumbnail_view: Default::default(),
    };
    model.validate().unwrap();
    let material = MaterialAsset {
        model: MaterialModel::Unlit {
            color: [1.0, 0.0, 0.0, 1.0],
        },
        alpha: AlphaMode::Opaque,
        double_sided: false,
        textures: vec![],
    };
    material.validate().unwrap();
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
                [1.0; 3],
                [0.0, 0.0, 0.0, 1.0],
                [0.0, 0.0, 0.5],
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
        MeshSource {
            model_version,
            material_version,
            model,
            material,
            bytes,
        },
        projection,
    )
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn opaque_mesh_occludes_behind_splats_and_survives_translucent_front_splats() {
    let mut rig = Rig::new().await;
    let scope = rig
        .ctx
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let (source, projection) = red_mesh();
    rig.renderer.update(&projection, &source).unwrap();
    let resources = rig.renderer.stats();
    let mut behind =
        SplatRenderer::new(&rig.ctx, &[gaussian(0.75, [0.2; 3], [0.0, 0.0, 1.0, 0.5])]).unwrap();
    let mut front =
        SplatRenderer::new(&rig.ctx, &[gaussian(0.25, [0.2; 3], [0.0, 0.0, 1.0, 0.5])]).unwrap();
    let camera = camera(false, 0.0);
    let a = behind.prepare(camera, (SIZE, SIZE), settings()).unwrap();
    let b = front.prepare(camera, (SIZE, SIZE), settings()).unwrap();
    let mut encoder = rig.ctx.device().create_command_encoder(&Default::default());
    let a = rig.encode(&mut encoder, &behind, &a, camera);
    let b = rig.encode(&mut encoder, &front, &b, camera);
    rig.ctx.queue().submit(Some(encoder.finish()));
    let a = a.read(&rig.ctx).await;
    let b = b.read(&rig.ctx).await;
    a.expect_linear(CENTER, CENTER, [1.0, 0.0, 0.0, 1.0]);
    a.expect_display(CENTER, CENTER, [255, 0, 0, 255]);
    b.expect_linear(CENTER, CENTER, [0.5, 0.0, 0.5, 1.0]);
    b.expect_display(CENTER, CENTER, [188, 0, 188, 255]);
    assert_eq!(
        resources,
        rig.renderer.stats(),
        "Gaussian draws changed Mesh resources"
    );
    assert_eq!(
        rig.view.stats().draw_calls,
        1,
        "Gaussian draws leaked into Mesh accounting"
    );
    let error = scope.pop().await;
    assert!(error.is_none(), "Gaussian GPU validation error: {error:?}");
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn two_prepared_cameras_keep_their_own_uniforms_and_order_in_one_encoder() {
    let mut rig = Rig::new().await;
    let scope = rig
        .ctx
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let mut splats = SplatRenderer::new(&rig.ctx, &overlapping(0.1)).unwrap();
    let left = camera(false, -0.375);
    let right = camera(true, 0.375);
    // Prepare BOTH bindings before either pass. Reusing mutable camera/index
    // buffers would silently change the first view to the second view here.
    let a = splats.prepare(left, (SIZE, SIZE), settings()).unwrap();
    let b = splats.prepare(right, (SIZE, SIZE), settings()).unwrap();
    let mut encoder = rig.ctx.device().create_command_encoder(&Default::default());
    let a = rig.encode(&mut encoder, &splats, &a, left);
    let b = rig.encode(&mut encoder, &splats, &b, right);
    rig.ctx.queue().submit(Some(encoder.finish()));
    let a = a.read(&rig.ctx).await;
    let b = b.read(&rig.ctx).await;
    a.expect_linear(20, CENTER, [0.5, 0.0, 0.25, 1.0]);
    a.expect_linear(44, CENTER, [0.0, 0.0, 0.0, 1.0]);
    b.expect_linear(20, CENTER, [0.0, 0.0, 0.0, 1.0]);
    b.expect_linear(44, CENTER, [0.25, 0.0, 0.5, 1.0]);
    let error = scope.pop().await;
    assert!(error.is_none(), "Gaussian GPU validation error: {error:?}");
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn translation_and_zoom_reuse_sort_uploads_without_reusing_camera_uniforms() {
    let mut rig = Rig::new().await;
    let scope = rig
        .ctx
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let mut splats = SplatRenderer::new(&rig.ctx, &overlapping(0.1)).unwrap();
    let original = camera(false, 0.0);
    let mut translated = camera(false, 0.25);
    translated.origin[0] = 0.25;
    let mut zoomed = original;
    zoomed.view_projection[0][0] = 2.0;
    zoomed.view_projection[1][1] = 2.0;
    let a = splats.prepare(original, (SIZE, SIZE), settings()).unwrap();
    assert_eq!(splats.stats.sort_upload_bytes, 8);
    let b = splats
        .prepare(translated, (SIZE, SIZE), settings())
        .unwrap();
    assert_eq!(
        splats.stats.sort_upload_bytes, 0,
        "translation reuploaded unchanged ordering"
    );
    let c = splats.prepare(zoomed, (SIZE, SIZE), settings()).unwrap();
    assert_eq!(
        splats.stats.sort_upload_bytes, 0,
        "focal-length change reuploaded unchanged ordering"
    );
    let mut encoder = rig.ctx.device().create_command_encoder(&Default::default());
    let a = rig.encode(&mut encoder, &splats, &a, original);
    let b = rig.encode(&mut encoder, &splats, &b, translated);
    let c = rig.encode(&mut encoder, &splats, &c, zoomed);
    rig.ctx.queue().submit(Some(encoder.finish()));
    let a = a.read(&rig.ctx).await;
    let b = b.read(&rig.ctx).await;
    let c = c.read(&rig.ctx).await;
    assert_eq!(
        a.display, b.display,
        "equivalent translated camera changed the image"
    );
    a.expect_linear(CENTER, CENTER, [0.5, 0.0, 0.25, 1.0]);
    c.expect_linear(CENTER, CENTER, [0.5, 0.0, 0.25, 1.0]);
    assert!(
        c.moments()[0] > 3.0 * a.moments()[0],
        "zoom did not update projected covariance"
    );
    let _ = splats
        .prepare(camera(true, 0.0), (SIZE, SIZE), settings())
        .unwrap();
    assert_eq!(
        splats.stats.sort_upload_bytes, 8,
        "direction reversal reused stale ordering"
    );
    let error = scope.pop().await;
    assert!(error.is_none(), "Gaussian GPU validation error: {error:?}");
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn anisotropic_covariance_rotates_the_actual_pixel_footprint_native() {
    pollster::block_on(anisotropic_covariance_rotates_the_actual_pixel_footprint());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn overlapping_gaussians_blend_in_linear_depth_order_in_both_directions_native() {
    pollster::block_on(overlapping_gaussians_blend_in_linear_depth_order_in_both_directions());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn opaque_mesh_occludes_behind_splats_and_survives_translucent_front_splats_native() {
    pollster::block_on(opaque_mesh_occludes_behind_splats_and_survives_translucent_front_splats());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn two_prepared_cameras_keep_their_own_uniforms_and_order_in_one_encoder_native() {
    pollster::block_on(two_prepared_cameras_keep_their_own_uniforms_and_order_in_one_encoder());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn translation_and_zoom_reuse_sort_uploads_without_reusing_camera_uniforms_native() {
    pollster::block_on(translation_and_zoom_reuse_sort_uploads_without_reusing_camera_uniforms());
}
