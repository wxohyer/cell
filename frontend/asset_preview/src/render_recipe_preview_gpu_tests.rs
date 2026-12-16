use super::*;
use render::{
    RenderContext,
    ui::external_image::{ExternalImageRegistry, ExternalImageTarget},
};
const EDGE: u32 = 128;
fn context() -> RenderContext<'static> {
    pollster::block_on(async {
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        descriptor.backends = wgpu::Backends::METAL;
        let instance = Arc::new(wgpu::Instance::new(descriptor));
        let adapter = instance.request_adapter(&Default::default()).await.unwrap();
        assert_eq!(adapter.get_info().backend, wgpu::Backend::Metal);
        eprintln!("Recipe Raster GPU: {:?}", adapter.get_info());
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .unwrap();
        RenderContext::new(instance, device, queue, None, None)
    })
}
fn pixels(
    context: &RenderContext<'_>,
    images: &mut ExternalImageRegistry,
    preview: &mut RenderRecipePreview,
    image: ExternalImageId,
) -> (Arc<ExternalImageTarget>, Vec<u8>) {
    let bounds = Rect::from_min_max(Vec2::ZERO, Vec2::splat(EDGE as f32));
    crate::preview_resource_frame::settle(context, images, |frame| {
        preview.encode(frame, image, bounds)?;
        Ok(preview.rendered_key().is_some())
    });
    let mut encoder = context.device().create_command_encoder(&Default::default());
    let mut pins = context.device_resources().new_frame().unwrap();
    preview
        .encode(
            &mut UiGpuFrame {
                resources: &mut render::core::frame_resources::FrameResourceBudget::new(
                    Default::default(),
                ),
                context,
                encoder: &mut encoder,
                pins: &mut pins,
                images,
                logical_size: Vec2::splat(EDGE as f32),
                physical_size: (EDGE, EDGE),
                scale_factor: 1.,
            },
            image,
            bounds,
        )
        .unwrap();
    let target = images.get(image).unwrap().clone();
    let buffer = context.device().create_buffer(&wgpu::BufferDescriptor {
        label: Some("Recipe Raster readback"),
        size: u64::from(EDGE * EDGE * 4),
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
                bytes_per_row: Some(EDGE * 4),
                rows_per_image: Some(EDGE),
            },
        },
        wgpu::Extent3d {
            width: EDGE,
            height: EDGE,
            depth_or_array_layers: 1,
        },
    );
    context
        .device_resources()
        .submit_tracked(encoder.finish(), pins)
        .unwrap();
    let (sender, receiver) = std::sync::mpsc::channel();
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |r| sender.send(r).unwrap());
    context
        .device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(30)),
        })
        .unwrap();
    receiver
        .recv_timeout(std::time::Duration::from_secs(30))
        .unwrap()
        .unwrap();
    let bytes = buffer.slice(..).get_mapped_range().unwrap().to_vec();
    buffer.unmap();
    (target, bytes)
}
pub(super) fn hdr(base: &Arc<RecipePreviewData>) -> Arc<RecipePreviewData> {
    // 精确规范 half proof；大于 1 的 RGB 保留为辐射值。
    let bytes: Arc<[u8]> = vec![
        0, 0x40, 0, 0x34, 0, 0x34, 0, 0x3c, 0, 0x34, 0, 0x40, 0, 0x34, 0, 0x3c,
    ]
    .into();
    let version = geometry::version();
    let block = DataBlock {
        role: "pixels/0".into(),
        blob: db::BlobId::for_bytes(&bytes),
        len: 16,
    };
    let t = TextureAsset {
        encoding: cell_3d::asset::TextureEncoding::Raw,
        format: PixelFormat::Rgba16Float,
        origin: PixelOrigin::TopLeft,
        blocks: vec![block.clone()],
        mips: vec![TextureMip {
            width: 2,
            height: 1,
            chunks: vec![BlobSpan {
                role: block.role.clone(),
                offset: 0,
                len: 16,
            }],
        }],
    };
    let proof = Arc::new(t.decode_verified_mips(1024, |_| Some(&bytes)).unwrap());
    let prepared = Arc::new(
        render::three_d::environment_texture::prepare_environment_from_texture(
            &proof,
            Default::default(),
            Default::default(),
            48 * 1024 * 1024,
            &|| false,
        )
        .unwrap(),
    );
    let env = Arc::new(AssetResourceSnapshot {
        project: base.key().version.project,
        project_revision: base.key().version.project_revision,
        root: version,
        kind: db::AssetKind::Texture,
        effects: Default::default(),
        model_animations: Default::default(),
        models: Default::default(),
        materials: Default::default(),
        textures: BTreeMap::from([(version, Arc::new(t.clone()))]),
        blocks: BTreeMap::from([(block.blob, bytes)]),
        current_versions: BTreeMap::from([(version.asset, version)]),
        stats: Default::default(),
        demand: cell_3d::display::ResourceDemand::FULL,
        prepared: editor_resources::PreparedResources::from_verified(
            Default::default(),
            BTreeMap::from([(version, proof)]),
        ),
    });
    let mut d = base.definition().clone();
    d.environment = RecipeEnvironment::Texture {
        texture: AssetRef {
            asset: version.asset,
            revision: Some(version.revision),
        },
        mapping: RecipeEnvironmentMapping::EquirectangularLinearRec709Radiance,
    };
    let mut key = base.key().clone();
    key.candidate_generation += 1;
    key.kind = RecipeCandidateKind::Draft;
    key.environment = RecipePreviewEnvironmentKey::Texture {
        version,
        content_hash: db::BlobId::for_bytes(
            &AssetDocument::new(AssetData::Texture(t.clone()))
                .encode()
                .unwrap(),
        ),
        mip_fingerprint: t.mip_fingerprint().unwrap(),
    };
    Arc::new(
        RecipePreviewData::new(key, Arc::new(d), base.model().clone(), Some(env), prepared)
            .unwrap(),
    )
}
fn changed(a: &[u8], b: &[u8]) -> usize {
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0.iter())
        .filter(|(a, b)| (0..3).any(|i| a[i].abs_diff(b[i]) > 5))
        .count()
}
#[test]
#[ignore = "exclusive real Metal Recipe Raster acceptance"]
fn recipe_raster_fixed_author_draft_cancel_environment_and_retirement_pixels() {
    let context = context();
    let validation = context
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let mut ui =
        render::UiMeshRenderer::new_with_format(&context, wgpu::TextureFormat::Rgba8UnormSrgb);
    let images = ui.external_images_mut();
    let image = ExternalImageId::new();
    let source = model();
    let author = data(source.clone(), 0.04);
    let black = data(source, 0.);
    let mut preview = RenderRecipePreview::default();
    preview.set_data(Some(author.clone()));
    let (_, baseline) = pixels(&context, images, &mut preview, image);
    let generation = preview.model.resource_update_generation();
    let mut def = author.definition().clone();
    def.settings.output.exposure_ev = 2.;
    let mut key = author.key().clone();
    key.kind = RecipeCandidateKind::Draft;
    key.candidate_generation += 1;
    let draft = Arc::new(
        RecipePreviewData::new(
            key,
            Arc::new(def),
            author.model().clone(),
            None,
            author.prepared_environment().clone(),
        )
        .unwrap(),
    );
    preview.set_data(Some(draft.clone()));
    let (_, brighter) = pixels(&context, images, &mut preview, image);
    assert!(changed(&baseline, &brighter) > 1000);
    assert_eq!(
        preview.model.resource_update_generation(),
        generation,
        "uniform Draft may not rebuild geometry"
    );
    let mut dirty_key = draft.key().clone();
    dirty_key.kind = RecipeCandidateKind::Author;
    dirty_key.version.author_revision += 1;
    dirty_key.baseline.dirty = true;
    dirty_key.baseline.content_hash = db::BlobId::for_bytes(b"confirmed unsaved fixture recipe");
    dirty_key.candidate_generation += 1;
    let dirty_author = Arc::new(
        RecipePreviewData::new(
            dirty_key,
            Arc::new(draft.definition().clone()),
            draft.model().clone(),
            None,
            draft.prepared_environment().clone(),
        )
        .unwrap(),
    );
    preview.set_data(Some(dirty_author));
    let (_, dirty) = pixels(&context, images, &mut preview, image);
    assert_eq!(
        brighter, dirty,
        "confirmed unsaved Author retains Draft pixels"
    );
    preview.set_data(Some(author.clone()));
    let (_, cancel) = pixels(&context, images, &mut preview, image);
    assert_eq!(baseline, cancel);
    preview.set_data(Some(black));
    let (_, dark) = pixels(&context, images, &mut preview, image);
    assert!(
        dark.as_chunks::<4>()
            .0
            .iter()
            .all(|p| p[..3].iter().all(|v| *v <= 1)),
        "None is real black, not old ambient"
    );
    assert!(changed(&dark, &baseline) > 1000);
    let hdr = hdr(&author);
    preview.set_data(Some(hdr.clone()));
    let (_, hdr_pixels) = pixels(&context, images, &mut preview, image);
    assert!(changed(&hdr_pixels, &baseline) > 1000);
    let mut def = hdr.definition().clone();
    def.settings.trace.environment_rotation_radians = std::f32::consts::PI;
    let mut key = hdr.key().clone();
    key.candidate_generation += 1;
    let rotated = Arc::new(
        RecipePreviewData::new(
            key,
            Arc::new(def),
            hdr.model().clone(),
            hdr.environment_snapshot().cloned(),
            hdr.prepared_environment().clone(),
        )
        .unwrap(),
    );
    preview.set_data(Some(rotated));
    let (_, rotate) = pixels(&context, images, &mut preview, image);
    assert!(changed(&hdr_pixels, &rotate) > 1000);
    let mut def = author.definition().clone();
    def.settings.trace.background = RecipeBackground::Transparent;
    let mut key = author.key().clone();
    key.candidate_generation += 20;
    let transparent = Arc::new(
        RecipePreviewData::new(
            key,
            Arc::new(def),
            author.model().clone(),
            None,
            author.prepared_environment().clone(),
        )
        .unwrap(),
    );
    preview.set_data(Some(transparent));
    let (_, alpha) = pixels(&context, images, &mut preview, image);
    assert!(alpha.as_chunks::<4>().0.iter().any(|p| p[3] == 0));
    preview.invalidate("permission lease retired");
    let mut encoder = context.device().create_command_encoder(&Default::default());
    let mut pins = context.device_resources().new_frame().unwrap();
    preview
        .encode(
            &mut UiGpuFrame {
                resources: &mut render::core::frame_resources::FrameResourceBudget::new(
                    Default::default(),
                ),
                context: &context,
                encoder: &mut encoder,
                pins: &mut pins,
                images,
                logical_size: Vec2::splat(EDGE as f32),
                physical_size: (EDGE, EDGE),
                scale_factor: 1.,
            },
            image,
            Rect::from_min_max(Vec2::ZERO, Vec2::splat(EDGE as f32)),
        )
        .unwrap();
    assert!(images.get(image).is_none());
    assert!(preview.rendered_key().is_none());
    context
        .device_resources()
        .submit_tracked(encoder.finish(), pins)
        .unwrap();
    assert!(pollster::block_on(validation.pop()).is_none());
    if let Ok(path) = std::env::var("CELL_RECIPE_PREVIEW_OUTPUT") {
        std::fs::create_dir_all(&path).unwrap();
        for (name, bytes) in [
            ("author", baseline),
            ("draft", brighter),
            ("cancel", cancel),
            ("dirty-author", dirty),
            ("black", dark),
            ("hdr", hdr_pixels),
            ("rotated", rotate),
            ("transparent", alpha),
        ] {
            image::save_buffer(
                std::path::Path::new(&path).join(format!("{name}.png")),
                &bytes,
                EDGE,
                EDGE,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
    }
}
