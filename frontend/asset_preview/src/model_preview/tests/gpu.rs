use super::*;
use cell_3d::gaussian::GaussianCloud;
use cell_3d::gaussian::{GaussianSplat, SH_DC};
use render::{
    RenderContext,
    ui::external_image::{ExternalImageRegistry, ExternalImageTarget},
};

const EDGE: u32 = 192;

pub(super) fn benchmark_loaded_on_gpu(data: &crate::model_data::ModelPreviewData, round: usize) {
    let crate::model_data::ModelPreviewData::Mesh { snapshot, .. } = data else {
        return;
    };
    // 设备/UI 创建属于应用启动，不计作已有 Workbench 中打开模型。
    let context = context();
    let mut ui =
        render::UiMeshRenderer::new_with_format(&context, wgpu::TextureFormat::Rgba8UnormSrgb);
    let images = ui.external_images_mut();
    let image = ExternalImageId::new();
    let mut preview = ModelPreview::default();
    let mut previous_update = 0;
    for frame_index in 0..4 {
        let mut encoder = context.device().create_command_encoder(&Default::default());
        let mut pins = context.device_resources().new_frame().unwrap();
        let start = std::time::Instant::now();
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
                    logical_size: Vec2::new(800., 600.),
                    physical_size: (800, 600),
                    scale_factor: 1.,
                },
                image,
                Rect::from_min_max(Vec2::ZERO, Vec2::new(800., 600.)),
                Some(ModelPreviewSource::Mesh(snapshot)),
                None,
            )
            .unwrap();
        let encode_ms = start.elapsed().as_secs_f64() * 1000.;
        let wait = std::time::Instant::now();
        context
            .device_resources()
            .submit_tracked(encoder.finish(), pins)
            .unwrap();
        context
            .device()
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(30)),
            })
            .unwrap();
        let stats = preview.gpu.as_ref().unwrap().renderer.stats();
        eprintln!(
            "MODEL_OPEN_TIMING {}",
            serde_json::json!({"round":round,"frame":frame_index,"stats_scope":"last_successful_resource_update",
                "resource_update_this_frame":stats.update_generation != previous_update,"cpu_encode_ms":encode_ms,"submit_wait_ms":wait.elapsed().as_secs_f64()*1000.,"texture_bytes":stats.texture_bytes,"geometry_bytes":stats.geometry_bytes,
                "geometry_decode_bytes":stats.geometry_decode_bytes,"texture_decode_bytes":stats.texture_decode_bytes,
                "geometry_upload_bytes":stats.geometry_upload_bytes,"texture_upload_bytes":stats.texture_upload_bytes,
                "geometry_cache_hits":stats.geometry_cache_hits,"texture_cache_hits":stats.texture_cache_hits,
                "skin_palette_allocations":stats.skin_palette_allocations})
        );
        previous_update = stats.update_generation;
    }
}

/// 显式启用、针对调用方指定已发布项目的只读回归。
/// 走文档相同共享 GPU 路径，覆盖每个片段及全分辨率源纹理。
pub(super) fn verify_loaded_on_gpu(data: &crate::model_data::ModelPreviewData) {
    let crate::model_data::ModelPreviewData::Mesh {
        snapshot,
        animations,
    } = data
    else {
        return;
    };
    let context = context();
    let mut ui =
        render::UiMeshRenderer::new_with_format(&context, wgpu::TextureFormat::Rgba8UnormSrgb);
    let images = ui.external_images_mut();
    let mut preview = ModelPreview::default();
    let image = ExternalImageId::new();
    let source = ModelPreviewSource::Mesh(snapshot);
    let (_, rest) = pixels(&context, images, &mut preview, image, source, None);
    assert!(
        rest.as_chunks::<4>()
            .0
            .iter()
            .any(|pixel| pixel[0] != pixel[1] || pixel[1] != pixel[2])
    );
    image::save_buffer(
        std::env::temp_dir().join(format!("model-project-{}.png", snapshot.root.asset)),
        &rest,
        EDGE,
        EDGE,
        image::ColorType::Rgba8,
    )
    .unwrap();
    for (index, animation) in animations.iter().enumerate() {
        let clip = &animation.clip.clip;
        let mut differences = 0;
        let (_, first) = pixels(
            &context,
            images,
            &mut preview,
            image,
            source,
            Some((clip, 0.)),
        );
        for fraction in [0.25, 0.5, 0.75, 1.] {
            let (_, frame) = pixels(
                &context,
                images,
                &mut preview,
                image,
                source,
                Some((clip, clip.duration * fraction)),
            );
            differences += changed(&first, &frame);
            if fraction == 0.5 {
                image::save_buffer(
                    std::env::temp_dir().join(format!(
                        "model-project-{}-clip-{index}.png",
                        snapshot.root.asset
                    )),
                    &frame,
                    EDGE,
                    EDGE,
                    image::ColorType::Rgba8,
                )
                .unwrap();
            }
        }
        eprintln!(
            "verified clip {} ({:.3}s): {} changed pixels across sampled poses",
            clip.name, clip.duration, differences
        );
        assert!(
            differences > 0,
            "animated preview never changed: {}",
            clip.name
        );
    }
}
fn context() -> RenderContext<'static> {
    pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .expect("model viewer real GPU adapter");
        eprintln!("model viewer GPU: {:?}", adapter.get_info());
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
impl ModelPreview {
    /// One same-recipe diagnostic readback. Kept under gpu-acceptance.
    pub fn capture_fixed_raster_on_gpu(
        snapshot: &Arc<AssetResourceSnapshot>,
        clip: &AnimationClip,
        time: f64,
        recipe: ModelRecipeRaster,
    ) -> (StaticViewStats, Vec<u8>) {
        const SIDE: u32 = 512;
        assert_eq!(recipe.display.content_size, Some((SIDE, SIDE)));
        // Fixed recipes accept static input. Freeze into a disposable descriptor
        // using the canonical sampler rather than bypassing the renderer guard.
        let mut frozen = snapshot.as_ref().clone();
        let mut posed = frozen.models[&frozen.root].as_ref().clone();
        clip.apply_model_pose(&mut posed, time).unwrap();
        frozen.models.insert(frozen.root, Arc::new(posed));
        let frozen = Arc::new(frozen);
        let context = context();
        let mut ui =
            render::UiMeshRenderer::new_with_format(&context, wgpu::TextureFormat::Rgba8UnormSrgb);
        let mut preview = ModelPreview::default();
        preview.set_ground(false);
        preview.set_raster_quality(QualityProfile::High);
        preview.set_recipe_raster(Some(recipe)).unwrap();
        let (_, rgba) = pixels_at::<SIDE>(
            &context,
            ui.external_images_mut(),
            &mut preview,
            ExternalImageId::new(),
            ModelPreviewSource::Mesh(&frozen),
            None,
        );
        let stats = preview
            .last_encoded_stats()
            .expect("no raster frame encoded");
        assert_eq!(stats.quality, Some(QualityProfile::High));
        assert_eq!(stats.target_size, (SIDE, SIDE));
        assert!(stats.studio_ibl && stats.triangles > 0);
        (stats, rgba)
    }

    /// Opt-in native GPU fixture only. Capture real raster outputs for one
    /// immutable pose; do not fold readback/wait cost into frame timing.
    pub fn capture_raster_tiers_on_gpu(
        snapshot: &Arc<AssetResourceSnapshot>,
        clip: &AnimationClip,
        time: f64,
    ) -> [(StaticViewStats, Vec<u8>); 3] {
        const SIDE: u32 = 1024;
        let context = context();
        let mut ui =
            render::UiMeshRenderer::new_with_format(&context, wgpu::TextureFormat::Rgba8UnormSrgb);
        let mut preview = ModelPreview::default();
        preview.orbit.set_standard_view(StandardView::Front);
        preview.set_ground(false);
        let image = ExternalImageId::new();
        let mut pinned = None;
        [
            QualityProfile::Low,
            QualityProfile::Balanced,
            QualityProfile::High,
        ]
        .map(|quality| {
            preview.set_raster_quality(quality);
            let (_, rgba) = pixels_at::<SIDE>(
                &context,
                ui.external_images_mut(),
                &mut preview,
                image,
                ModelPreviewSource::Mesh(snapshot),
                Some((clip, time)),
            );
            let stats = preview
                .last_encoded_stats()
                .expect("no raster frame encoded");
            let generation = preview
                .gpu
                .as_ref()
                .unwrap()
                .renderer
                .stats()
                .update_generation;
            // Pages warm up incrementally, so identical instances can use fewer draws.
            let identity = (preview.orbit, generation, stats.triangles, stats.instances);
            assert_eq!(
                *pinned.get_or_insert(identity),
                identity,
                "pose or resources changed"
            );
            assert_eq!(stats.target_size, (SIDE, SIDE));
            assert_eq!(stats.quality, Some(quality));
            assert_eq!(stats.filters, RasterFilters::for_quality(quality));
            assert!(stats.studio_ibl && stats.triangles > 0 && stats.draw_calls > 0);
            (stats, rgba)
        })
    }
}

fn pixels(
    context: &RenderContext<'_>,
    images: &mut ExternalImageRegistry,
    preview: &mut ModelPreview,
    image: ExternalImageId,
    source: ModelPreviewSource<'_>,
    animation: Option<(&AnimationClip, f64)>,
) -> (Arc<ExternalImageTarget>, Vec<u8>) {
    pixels_at::<EDGE>(context, images, preview, image, source, animation)
}

fn pixels_at<const SIDE: u32>(
    context: &RenderContext<'_>,
    images: &mut ExternalImageRegistry,
    preview: &mut ModelPreview,
    image: ExternalImageId,
    source: ModelPreviewSource<'_>,
    animation: Option<(&AnimationClip, f64)>,
) -> (Arc<ExternalImageTarget>, Vec<u8>) {
    assert_eq!((SIDE * 4) % wgpu::COPY_BYTES_PER_ROW_ALIGNMENT, 0);
    crate::preview_resource_frame::settle(context, images, |frame| {
        frame.logical_size = Vec2::splat(SIDE as f32);
        frame.physical_size = (SIDE, SIDE);
        preview.encode(
            frame,
            image,
            Rect::from_min_max(Vec2::ZERO, Vec2::splat(SIDE as f32)),
            Some(source),
            animation,
        )?;
        Ok(preview.gpu.as_ref().is_some_and(|g| {
            !g.renderer.streamed_status().pending
                && g.gaussian
                    .as_ref()
                    .is_none_or(|cloud| !cloud.streamed_status().pending)
        }) && !preview.budget_deferred())
    });
    let mut encoder = context.device().create_command_encoder(&Default::default());
    let mut pins = context.device_resources().new_frame().unwrap();
    let mut frame = UiGpuFrame {
        resources: &mut render::core::frame_resources::FrameResourceBudget::new(Default::default()),
        context,
        encoder: &mut encoder,
        pins: &mut pins,
        images,
        logical_size: Vec2::splat(SIDE as f32),
        physical_size: (SIDE, SIDE),
        scale_factor: 1.,
    };
    preview
        .encode(
            &mut frame,
            image,
            Rect::from_min_max(Vec2::ZERO, Vec2::splat(SIDE as f32)),
            Some(source),
            animation,
        )
        .unwrap();
    let target = frame.images.get(image).unwrap().clone();
    let buffer = context.device().create_buffer(&wgpu::BufferDescriptor {
        label: Some("model-view-test-readback"),
        size: u64::from(SIDE * SIDE * 4),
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
                bytes_per_row: Some(SIDE * 4),
                rows_per_image: Some(SIDE),
            },
        },
        wgpu::Extent3d {
            width: SIDE,
            height: SIDE,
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
        .map_async(wgpu::MapMode::Read, move |result| {
            sender.send(result).unwrap();
        });
    context
        .device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(20)),
        })
        .unwrap();
    receiver
        .recv_timeout(std::time::Duration::from_secs(20))
        .unwrap()
        .unwrap();
    let bytes = buffer
        .slice(..)
        .get_mapped_range()
        .expect("GPU readback range must be mapped")
        .to_vec();
    buffer.unmap();
    assert!(bytes.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
    (target, bytes)
}
fn changed(a: &[u8], b: &[u8]) -> usize {
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0)
        .filter(|(a, b)| (0..3).any(|i| a[i].abs_diff(b[i]) > 12))
        .count()
}

#[test]
#[ignore = "requires real GPU; explicit animated Model fit acceptance"]
fn model_fit_uses_current_pose_without_tracking_playback_or_floor() {
    let context = context();
    let mut ui =
        render::UiMeshRenderer::new_with_format(&context, wgpu::TextureFormat::Rgba8UnormSrgb);
    let images = ui.external_images_mut();
    let image = ExternalImageId::new();
    let snapshot = mesh_snapshot(false);
    let mut animation = clip(snapshot.models[&snapshot.root].nodes[0].id.clone());
    animation.tracks[0].translation.as_mut().unwrap().values[3] = 20.;
    let mut preview = ModelPreview::default();
    preview.set_environment(None);
    let (_, fitted) = pixels(
        &context,
        images,
        &mut preview,
        image,
        ModelPreviewSource::Mesh(&snapshot),
        Some((&animation, 1.)),
    );
    assert_eq!(
        preview.orbit.focus(),
        [20., 0., 0.],
        "initial fit must use the already sampled pose, excluding the floor at origin"
    );
    let expected = Some(WorldBounds {
        min: [19., -1., -1.],
        max: [21., 1., 1.],
    });
    assert_eq!(
        preview
            .gpu
            .as_ref()
            .unwrap()
            .prepared
            .as_ref()
            .unwrap()
            .current_subject_bounds,
        expected
    );
    let visible_blue = fitted
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[2] > p[0].saturating_add(25))
        .count();
    assert!(
        visible_blue > 500,
        "animated subject must be visibly framed: {visible_blue}"
    );
    let fixed_orbit = preview.orbit;
    pixels(
        &context,
        images,
        &mut preview,
        image,
        ModelPreviewSource::Mesh(&snapshot),
        Some((&animation, 0.)),
    );
    assert_eq!(
        preview.orbit, fixed_orbit,
        "playback updates must not automatically move or zoom the camera"
    );
    preview.fit_requested = true;
    let (_, refitted) = pixels(
        &context,
        images,
        &mut preview,
        image,
        ModelPreviewSource::Mesh(&snapshot),
        Some((&animation, 0.)),
    );
    assert_eq!(
        preview.orbit.focus(),
        [0.; 3],
        "explicit fit must also use a cached paused pose"
    );
    assert!(
        changed(&fitted, &refitted) > 500,
        "the studio floor remains independent of animated subject fitting"
    );
    for (name, bytes) in [("animated-fit", fitted), ("rest-refit", refitted)] {
        image::save_buffer(
            format!("/tmp/cell-model-preview-{name}.png"),
            &bytes,
            EDGE,
            EDGE,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
}

#[test]
#[ignore = "requires real GPU; explicit Mesh/animation/Gaussian viewer acceptance"]
fn model_viewer_mesh_skin_gaussian_share_frame_and_clear_failed_images() {
    let context = context();
    let mut ui =
        render::UiMeshRenderer::new_with_format(&context, wgpu::TextureFormat::Rgba8UnormSrgb);
    let images = ui.external_images_mut();
    let image = ExternalImageId::new();
    let snapshot = mesh_snapshot(true);
    let animation = clip(local("joint"));
    let mut preview = ModelPreview::default();
    let (target, rest) = pixels(
        &context,
        images,
        &mut preview,
        image,
        ModelPreviewSource::Mesh(&snapshot),
        None,
    );
    let (_, animated) = pixels(
        &context,
        images,
        &mut preview,
        image,
        ModelPreviewSource::Mesh(&snapshot),
        Some((&animation, 0.5)),
    );
    assert!(
        changed(&rest, &animated) > 500,
        "bone pose must change real model pixels"
    );
    let (same_target, restored) = pixels(
        &context,
        images,
        &mut preview,
        image,
        ModelPreviewSource::Mesh(&snapshot),
        None,
    );
    assert!(Arc::ptr_eq(&target, &same_target));
    assert_eq!(rest, restored);
    assert!(Arc::ptr_eq(
        &preview.gpu.as_ref().unwrap().device,
        &context.shared_device()
    ));
    preview.set_ground(false);
    let (_, no_floor) = pixels(
        &context,
        images,
        &mut preview,
        image,
        ModelPreviewSource::Mesh(&snapshot),
        None,
    );
    assert!(
        changed(&rest, &no_floor) > 500,
        "skinned subject and neutral depth floor coexist"
    );
    let mut sh = [[0.; 3]; 16];
    sh[0] = [1.4, -0.4, -0.4].map(|v| v / SH_DC);
    let cloud = Arc::new(
        GaussianCloud::new(
            vec![GaussianSplat {
                position: [0.; 3],
                scale: [0.65, 0.25, 0.2],
                rotation_wxyz: [1., 0., 0., 0.],
                opacity: 0.98,
                sh,
            }],
            0,
        )
        .unwrap(),
    );
    let cloud = Arc::new(GaussianPreviewResource {
        project: snapshot.project,
        version: snapshot.root,
        cloud: cloud.clone(),
    });
    preview.set_ground(true);
    preview.fit_requested = true;
    let (_, gaussian) = pixels(
        &context,
        images,
        &mut preview,
        image,
        ModelPreviewSource::Gaussian(&cloud),
        None,
    );
    assert!(
        gaussian
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] > p[1].saturating_add(25))
            .count()
            > 100,
        "Gaussian ellipse must be visible in HDR composition"
    );
    let cached_camera = preview.gpu.as_ref().unwrap().gaussian_camera;
    preview.set_exposure(2.);
    let (_, bright) = pixels(
        &context,
        images,
        &mut preview,
        image,
        ModelPreviewSource::Gaussian(&cloud),
        None,
    );
    assert_eq!(cached_camera, preview.gpu.as_ref().unwrap().gaussian_camera);
    assert!(
        changed(&gaussian, &bright) > 500,
        "Gaussian and background share scene exposure"
    );
    for (name, bytes) in [
        ("mesh-rest", rest),
        ("mesh-skin", animated),
        ("mesh-no-floor", no_floor),
        ("gaussian", gaussian),
        ("gaussian-bright", bright),
    ] {
        image::save_buffer(
            format!("/tmp/cell-model-preview-{name}.png"),
            &bytes,
            EDGE,
            EDGE,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    let mut encoder = context.device().create_command_encoder(&Default::default());
    let mut pins = context.device_resources().new_frame().unwrap();
    let mut frame = UiGpuFrame {
        resources: &mut render::core::frame_resources::FrameResourceBudget::new(Default::default()),
        context: &context,
        encoder: &mut encoder,
        pins: &mut pins,
        images,
        logical_size: Vec2::splat(EDGE as f32),
        physical_size: (EDGE, EDGE),
        scale_factor: 1.,
    };
    assert!(
        preview
            .encode(
                &mut frame,
                image,
                Rect::from_min_max(Vec2::ZERO, Vec2::splat(EDGE as f32)),
                None,
                None
            )
            .is_err()
    );
    assert!(frame.images.get(image).is_none());
    assert!(preview.gpu.is_none());
}

#[test]
#[ignore = "requires a real GPU"]
fn model_stage_changes_shape_and_color_without_reframing_or_replacing_mesh_on_tint() {
    let context = context();
    let mut ui =
        render::UiMeshRenderer::new_with_format(&context, wgpu::TextureFormat::Rgba8UnormSrgb);
    let images = ui.external_images_mut();
    let image = ExternalImageId::new();
    let snapshot = mesh_snapshot(false);
    let source = ModelPreviewSource::Mesh(&snapshot);
    let mut preview = ModelPreview::default();
    let stage = |index| StageSurface {
        index,
        color: math::Color32::from_rgb(115, 115, 115),
        parameters: Default::default(),
    };
    preview.set_stage(stage(0));
    let (_, disc) = pixels(&context, images, &mut preview, image, source, None);
    let orbit = preview.orbit;
    preview.set_stage(stage(1));
    let (_, plane) = pixels(&context, images, &mut preview, image, source, None);
    assert!(changed(&disc, &plane) > 300);
    let surface_ids = |preview: &ModelPreview| {
        preview
            .gpu
            .as_ref()
            .unwrap()
            .prepared
            .as_ref()
            .unwrap()
            .stage_parts
            .iter()
            .map(|part| part.geometry.model.version)
            .collect::<Vec<_>>()
    };
    for (index, count) in [(2, 1), (3, 3)] {
        preview.set_stage(stage(index));
        let (_, studio) = pixels(&context, images, &mut preview, image, source, None);
        assert!(changed(&plane, &studio) > 300);
        let previous_geometry = surface_ids(&preview);
        assert_eq!(previous_geometry.len(), count);
        assert_eq!(
            preview.gpu.as_ref().unwrap().renderer.stats().draws,
            1 + count
        );
        preview.set_stage(StageSurface {
            color: math::Color32::from_rgb(200, 45, 55),
            ..stage(index)
        });
        let (_, tinted) = pixels(&context, images, &mut preview, image, source, None);
        assert!(changed(&tinted, &studio) > 300);
        assert_eq!(surface_ids(&preview), previous_geometry);
        assert_eq!(
            preview
                .gpu
                .as_ref()
                .unwrap()
                .renderer
                .stats()
                .geometry_upload_bytes,
            0
        );
    }
    preview.set_ground(false);
    let (_, subject) = pixels(&context, images, &mut preview, image, source, None);
    assert_eq!(preview.gpu.as_ref().unwrap().renderer.stats().draws, 1);
    preview.set_ground(true);
    for (index, count) in [(4, 1), (5, 2), (6, 3), (7, 3), (8, 3)] {
        preview.set_stage(stage(index));
        let (_, rendered) = pixels(&context, images, &mut preview, image, source, None);
        assert_eq!(
            preview.gpu.as_ref().unwrap().renderer.stats().draws,
            1 + count
        );
        assert!(changed(&subject, &rendered) > 300, "stage {index}");
        assert_eq!(preview.orbit, orbit);
    }
    preview.set_stage(stage(0));
    let (_, restored) = pixels(&context, images, &mut preview, image, source, None);
    assert_eq!(preview.orbit, orbit);
    assert_eq!(disc, restored);
}

#[test]
#[ignore = "requires a real GPU"]
fn mesh_shading_switch_draws_edges_clay_and_original_material_on_the_same_pose() {
    let context = context();
    let mut ui =
        render::UiMeshRenderer::new_with_format(&context, wgpu::TextureFormat::Rgba8UnormSrgb);
    let images = ui.external_images_mut();
    let image = ExternalImageId::new();
    let snapshot = mesh_snapshot(true);
    let source = ModelPreviewSource::Mesh(&snapshot);
    let animation = clip(local("joint"));
    let mut preview = ModelPreview::default();
    preview.set_ground(false);
    preview.set_environment(None);

    let (target, material) = pixels(&context, images, &mut preview, image, source, None);
    let orbit = preview.orbit;
    let generation = preview.resource_update_generation();
    use cell_3d::display::QualityProfile;
    let high = preview.last_encoded_stats().unwrap();
    assert_eq!(high.quality, Some(QualityProfile::High));
    assert!(high.filters.edge_antialiasing && high.filters.high_quality_pbr);
    preview.set_raster_quality(QualityProfile::Low);
    let (_, low) = pixels(&context, images, &mut preview, image, source, None);
    assert!(changed(&material, &low) > 0);
    assert!(
        !preview
            .last_encoded_stats()
            .unwrap()
            .filters
            .edge_antialiasing
    );
    preview.set_raster_quality(QualityProfile::High);
    let (_, again) = pixels(&context, images, &mut preview, image, source, None);
    assert_eq!(again, material);
    assert_eq!(preview.resource_update_generation(), generation);

    preview.set_shading(ModelPreviewShading::Clay);
    let (_, clay) = pixels(&context, images, &mut preview, image, source, None);
    assert_eq!(preview.resource_update_generation(), generation);
    let clay_pixels = clay.as_chunks::<4>().0;
    let whites = clay_pixels
        .iter()
        .filter(|p| p[0] > 120 && p[0].abs_diff(p[2]) < 3)
        .count();
    assert!(whites > 500, "neutral matte surfaces: {whites}");
    assert!(changed(&material, &clay) > 500);

    preview.set_shading(ModelPreviewShading::Wireframe);
    let (_, wire) = pixels(&context, images, &mut preview, image, source, None);
    let wire_generation = preview.resource_update_generation();
    assert!(wire_generation > generation);
    let edge_count = wire
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[1] > 120 && p[2] > p[0].saturating_add(25))
        .count();
    assert!(edge_count > 100, "visible cyan mesh edges: {edge_count}");
    assert!(changed(&wire, &clay) > 500);
    assert_eq!(preview.orbit, orbit);

    preview.set_shading(ModelPreviewShading::Material);
    let (same_target, restored) = pixels(&context, images, &mut preview, image, source, None);
    assert!(Arc::ptr_eq(&target, &same_target));
    assert_eq!(restored, material);
    assert_eq!(preview.resource_update_generation(), wire_generation);

    preview.set_shading(ModelPreviewShading::Wireframe);
    let (_, animated_wire) = pixels(
        &context,
        images,
        &mut preview,
        image,
        source,
        Some((&animation, 0.6)),
    );
    assert!(
        changed(&wire, &animated_wire) > 500,
        "wire edges follow skinning"
    );
    assert_eq!(preview.orbit, orbit);

    let subject = snapshot.models[&snapshot.root].nodes[0].id.clone();
    preview.set_hidden_nodes([subject].into_iter().collect());
    let (_, hidden_wire) = pixels(&context, images, &mut preview, image, source, None);
    assert!(
        hidden_wire
            .as_chunks::<4>()
            .0
            .windows(2)
            .all(|pair| pair[0] == pair[1]),
        "hiding the node removes the rendered mesh edges",
    );
}

#[test]
#[ignore = "requires a real GPU"]
fn model_viewport_theme_changes_background_and_wire_without_reloading_the_model() {
    let context = context();
    let mut ui =
        render::UiMeshRenderer::new_with_format(&context, wgpu::TextureFormat::Rgba8UnormSrgb);
    let images = ui.external_images_mut();
    let image = ExternalImageId::new();
    let snapshot = mesh_snapshot(false);
    let source = ModelPreviewSource::Mesh(&snapshot);
    let mut preview = ModelPreview::default();
    preview.set_ground(false);
    preview.set_view_lighting(0, None);
    let light = scene_view::viewport_palette(&eui::Theme::light());
    let dark = scene_view::viewport_palette(&eui::Theme::dark());
    for shading in [
        ModelPreviewShading::Material,
        ModelPreviewShading::Clay,
        ModelPreviewShading::Wireframe,
    ] {
        preview.set_shading(shading);
        preview.viewport_palette = Some(light);
        let (target, bright) = pixels(&context, images, &mut preview, image, source, None);
        let generation = preview.resource_update_generation();
        let orbit = preview.orbit;
        preview.viewport_palette = Some(dark);
        let (same_target, dim) = pixels(&context, images, &mut preview, image, source, None);
        assert!(Arc::ptr_eq(&target, &same_target));
        assert_eq!(preview.resource_update_generation(), generation);
        assert_eq!(preview.orbit, orbit);
        for (frame, color) in [(&bright, light.studio), (&dim, dark.studio)] {
            for (actual, expected) in frame.iter().zip([color.r(), color.g(), color.b(), 255]) {
                assert!(actual.abs_diff(expected) <= 1);
            }
        }
        if shading == ModelPreviewShading::Wireframe {
            preview.viewport_palette = Some(ViewportPalette {
                wire: light.wire,
                ..dark
            });
            let (_, recolored) = pixels(&context, images, &mut preview, image, source, None);
            assert!(changed(&dim, &recolored) > 100);
        } else {
            let center = ((EDGE * EDGE + EDGE) * 2) as usize;
            assert_eq!(bright[center..center + 4], dim[center..center + 4]);
        }
    }
}

#[test]
#[ignore = "requires a real GPU"]
fn model_lighting_changes_rig_environment_and_surface_without_reloading_geometry() {
    let context = context();
    let mut ui =
        render::UiMeshRenderer::new_with_format(&context, wgpu::TextureFormat::Rgba8UnormSrgb);
    let images = ui.external_images_mut();
    let image = ExternalImageId::new();
    let snapshot = mesh_snapshot(false);
    let source = ModelPreviewSource::Mesh(&snapshot);
    let mut preview = ModelPreview::default();
    preview.set_ground(false);

    preview.set_view_lighting(0, None);
    let (_, studio) = pixels(&context, images, &mut preview, image, source, None);
    let generation = preview.resource_update_generation();
    for index in [0, 1, 2, 7, 8, 9] {
        preview.set_view_lighting(index, None);
        preview.set_studio_fill(0.);
        let (_, no_fill) = pixels(&context, images, &mut preview, image, source, None);
        preview.set_studio_fill(1.);
        let (_, with_fill) = pixels(&context, images, &mut preview, image, source, None);
        assert!(changed(&no_fill, &with_fill) > 200, "rig {index} fill");
    }
    preview.set_view_lighting(2, None);
    let (_, rim) = pixels(&context, images, &mut preview, image, source, None);
    assert!(
        changed(&studio, &rim) > 200,
        "studio rigs shade the same geometry differently"
    );

    let map = ModelEnvironment::prepare(2, 1, vec![[2.0, 0.1, 0.15], [0.1, 0.60, 1.70]], &|| false)
        .unwrap();
    preview.set_view_lighting(6, Some(map));
    preview.set_shading(ModelPreviewShading::Clay);
    let (_, clay) = pixels(&context, images, &mut preview, image, source, None);
    preview.set_environment(Some(StudioEnvironment {
        rotation_radians: std::f32::consts::PI,
        intensity: 1.,
        background: false,
    }));
    let (_, rotated) = pixels(&context, images, &mut preview, image, source, None);
    // Disable the background in both captures to isolate lighting on the mesh.
    preview.set_environment(Some(StudioEnvironment {
        rotation_radians: 0.,
        intensity: 1.,
        background: false,
    }));
    let (_, surface) = pixels(&context, images, &mut preview, image, source, None);
    assert!(
        changed(&rotated, &surface) > 200,
        "the mesh responds to the HDR orientation"
    );
    assert!(
        changed(&clay, &surface) > 500,
        "background uses the same HDR"
    );
    assert_eq!(preview.resource_update_generation(), generation);
}

#[test]
#[ignore = "requires WebGPU renderer and pixel readback"]
fn model_hdr_backdrop_keeps_detail_and_projection_leaves_subject_unchanged() {
    use crate::model_backdrop::{BackdropField, BackdropMode, BackdropSettings};
    let context = context();
    let mut ui =
        render::UiMeshRenderer::new_with_format(&context, wgpu::TextureFormat::Rgba8UnormSrgb);
    let images = ui.external_images_mut();
    let image = ExternalImageId::new();
    let snapshot = mesh_snapshot(false);
    let source = ModelPreviewSource::Mesh(&snapshot);
    let mut preview = ModelPreview::default();
    preview.set_ground(false);
    let low = vec![[0.46, 0.29, 0.18]; 8];
    let base = ModelEnvironment::prepare(4, 2, low.clone(), &|| false).unwrap();
    let high: Vec<_> = (0..1024 * 512)
        .map(|i| {
            let x = i % 1024;
            let y = i / 1024;
            if (x / 5 + y / 4) % 2 == 0 {
                [0.13, 0.9, 1.6]
            } else {
                [1.4, 0.21, 0.06]
            }
        })
        .collect();
    let visible =
        ModelEnvironment::prepare_with_backdrop(4, 2, low, (1024, 512, &high), &|| false).unwrap();
    preview.set_view_lighting(6, Some(base));
    let (_, legacy) = pixels(&context, images, &mut preview, image, source, None);
    let geometry = preview.resource_update_generation();
    preview.set_view_lighting(6, Some(visible));
    let (_, infinite) = pixels(&context, images, &mut preview, image, source, None);
    assert!(changed(&legacy, &infinite) > 500);
    let mut settings = BackdropSettings::default();
    settings.mode = BackdropMode::Grounded;
    assert!(settings.set(BackdropField::Exposure, -0.4, 1.));
    preview.set_backdrop(settings);
    let (_, grounded) = pixels(&context, images, &mut preview, image, source, None);
    assert!(changed(&infinite, &grounded) > 500);
    settings.mode = BackdropMode::LightingOnly;
    preview.set_backdrop(settings);
    let (_, hidden) = pixels(&context, images, &mut preview, image, source, None);
    assert!(changed(&grounded, &hidden) > 500);
    let center = ((EDGE * EDGE + EDGE) * 2) as usize;
    for pixels in [&infinite, &grounded, &hidden] {
        assert_eq!(legacy[center..center + 4], pixels[center..center + 4]);
    }
    assert_eq!(preview.resource_update_generation(), geometry);
    preview.set_backdrop(BackdropSettings::default());
    let (_, reset) = pixels(&context, images, &mut preview, image, source, None);
    assert_eq!(reset, infinite);
    if let Some(dir) = std::env::var_os("CELL_HDR_QA_IMAGES") {
        let dir = std::path::PathBuf::from(dir);
        for (name, rgba) in [
            ("legacy", legacy),
            ("infinite", infinite),
            ("grounded", grounded),
            ("only-lighting", hidden),
        ] {
            image::save_buffer(
                dir.join(format!("{name}.png")),
                &rgba,
                EDGE,
                EDGE,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
    }
}

#[test]
#[ignore = "requires a real GPU"]
fn queued_mesh_reuses_pixels_but_dropped_or_replaced_images_redraw() {
    let context = context();
    let mut ui =
        render::UiMeshRenderer::new_with_format(&context, wgpu::TextureFormat::Rgba8UnormSrgb);
    let images = ui.external_images_mut();
    let image = ExternalImageId::new();
    let snapshot = mesh_snapshot(false);
    let source = ModelPreviewSource::Mesh(&snapshot);
    let mut preview = ModelPreview::default();
    let (_, original) = pixels(&context, images, &mut preview, image, source, None);
    let discard = |preview: &mut ModelPreview, images: &mut ExternalImageRegistry| {
        let mut resources =
            render::core::frame_resources::FrameResourceBudget::new(Default::default());
        let mut encoder = context.device().create_command_encoder(&Default::default());
        let mut pins = context.device_resources().new_frame().unwrap();
        let size = Vec2::splat(EDGE as f32);
        preview
            .encode(
                &mut UiGpuFrame {
                    resources: &mut resources,
                    context: &context,
                    encoder: &mut encoder,
                    pins: &mut pins,
                    images,
                    logical_size: size,
                    physical_size: (EDGE, EDGE),
                    scale_factor: 1.,
                },
                image,
                Rect::from_min_max(Vec2::ZERO, size),
                Some(source),
                None,
            )
            .unwrap();
        resources.stats().dynamic_upload_reserved_bytes
    };
    assert_eq!(discard(&mut preview, images), 0);
    preview.set_exposure(0.25);
    assert!(discard(&mut preview, images) > 0);
    assert!(discard(&mut preview, images) > 0);
    let (_, darker) = pixels(&context, images, &mut preview, image, source, None);
    assert!(changed(&original, &darker) > 0);
    assert_eq!(discard(&mut preview, images), 0);
    images.unregister(image);
    assert!(discard(&mut preview, images) > 0);
}
