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
    // Device/UI creation is application startup, not opening a model in an existing workbench.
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

/// Opt-in, read-only regression against a caller-selected published project. Exercise the same
/// shared GPU path as the document, including every clip and full-resolution source textures.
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
fn pixels(
    context: &RenderContext<'_>,
    images: &mut ExternalImageRegistry,
    preview: &mut ModelPreview,
    image: ExternalImageId,
    source: ModelPreviewSource<'_>,
    animation: Option<(&AnimationClip, f64)>,
) -> (Arc<ExternalImageTarget>, Vec<u8>) {
    crate::preview_resource_frame::settle(context, images, |frame| {
        preview.encode(
            frame,
            image,
            Rect::from_min_max(Vec2::ZERO, Vec2::splat(EDGE as f32)),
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
        logical_size: Vec2::splat(EDGE as f32),
        physical_size: (EDGE, EDGE),
        scale_factor: 1.,
    };
    preview
        .encode(
            &mut frame,
            image,
            Rect::from_min_max(Vec2::ZERO, Vec2::splat(EDGE as f32)),
            Some(source),
            animation,
        )
        .unwrap();
    let target = frame.images.get(image).unwrap().clone();
    let buffer = context.device().create_buffer(&wgpu::BufferDescriptor {
        label: Some("model-view-test-readback"),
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
