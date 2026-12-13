use super::*;
use cell_3d::{
    light::{PointLight, PunctualLight},
    projection::{ProjectedCamera, ProjectedLight},
};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};

#[test]
fn unpublished_component_candidate_changes_only_matching_preview_projection() {
    let mut ids = SequenceIdGenerator::new(7);
    let project = ids.generate();
    let asset = ids.generate();
    let component = ids.generate();
    let entity = ids.generate();
    let other_component = ids.generate();
    let base = SceneProjection {
        lights: vec![ProjectedLight {
            id: ProjectedLightId::Author(ProjectedComponentId::Author(component)),
            light: PunctualLight::Point {
                color_linear: [1.; 3],
                intensity_candela: 100.,
                range_meters: Some(10.),
            },
            world: math::core::Affine3d::IDENTITY,
        }],
        cameras: vec![ProjectedCamera {
            component: ProjectedComponentId::Author(other_component),
            entity: ProjectedEntityId::Author(entity),
            projection: cell_3d::document::CameraProjection::Perspective,
            field_of_view: 60.,
            orthographic_height: 10.,
            near: 0.1,
            far: 100.,
            world: math::core::Affine3d::IDENTITY,
        }],
        ..Default::default()
    };
    let preview = ParameterPreview {
        project,
        asset,
        project_revision: cell_project::ProjectRevision::new(1),
        author_revision: 1,
        entity,
        component,
        kind: SceneComponentKind::PointLight(PointLight {
            color_linear: [0.5, 1., 1.],
            intensity_candela: 125.,
            range_meters: Some(10.),
        }),
    };
    let candidate = projected_parameter_candidate(&base, Some(&preview));
    assert_eq!(base.lights[0].light.intensity(), 100.);
    assert_eq!(candidate.lights[0].light.intensity(), 125.);
    assert_eq!(candidate.cameras, base.cameras);
}

#[test]
fn failed_gpu_candidate_does_not_poison_another_size_or_surface_on_same_author_revision() {
    use cell_3d::parametric::*;
    let mut ids = SequenceIdGenerator::new(331);
    let component = ids.generate();
    let baseline = CommitFailureKey {
        source: Some((
            ids.generate(),
            ids.generate(),
            cell_project::ProjectRevision::new(7),
            3,
        )),
        residency: Some(0),
        demand: Some(cell_3d::display::ResourceDemand::FULL),
        display: cell_3d::display::DisplayRequest::preset(
            cell_3d::display::DisplayPreset::EditFast,
            cell_3d::display::ViewPurpose::SceneEdit,
        ),
        upload_limit: 16 * 1024 * 1024,
        clip: None,
        seek_generation: 0,
        parametric: Some((
            component,
            ParametricMesh::Grid(GridMesh {
                x_segments: 256,
                z_segments: 256,
                ..Default::default()
            })
            .into_component(),
        )),
    };
    let mut rejection = Some((
        baseline.clone(),
        "GPU candidate admission failed".to_string(),
    ));
    assert!(reusable_commit_rejection(&mut rejection, &baseline).is_some());
    let mut smaller = baseline.clone();
    smaller.parametric = Some((
        component,
        ParametricMeshKind::Grid.default_mesh().into_component(),
    ));
    assert!(reusable_commit_rejection(&mut rejection, &smaller).is_none());
    assert!(rejection.is_none());
    rejection = Some((smaller.clone(), "material admission failed".into()));
    let mut changed_surface = smaller.clone();
    if let Some((_, SceneComponentKind::GridMesh(mesh))) = &mut changed_surface.parametric {
        mesh.surface.material = Some(cell_3d::asset::AssetRef {
            asset: ids.generate(),
            revision: None,
        });
    }
    assert_eq!(
        cell_3d::parametric::component_fingerprint(&smaller.parametric.as_ref().unwrap().1)
            .unwrap(),
        cell_3d::parametric::component_fingerprint(&changed_surface.parametric.as_ref().unwrap().1)
            .unwrap()
    );
    assert!(reusable_commit_rejection(&mut rejection, &changed_surface).is_none());
    assert!(rejection.is_none());
    assert_eq!(smaller.source, baseline.source);
    assert_eq!(changed_surface.source, baseline.source);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires actual GPU; generated ScenePreview streamed pixels and frozen presented camera"]
fn generated_scene_preview_pumps_mesh_uploads_and_freezes_pick_and_placement_camera() {
    use cell_3d::{document::*, parametric::*};
    use cell_graphics::paint_image::ExternalImageId;
    use eui_winit::UiGpuFrame;
    use render::ui::external_image::ExternalImageRegistry;
    let ctx = pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance.request_adapter(&Default::default()).await.unwrap();
        eprintln!("Generated ScenePreview GPU {:?}", adapter.get_info());
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .unwrap();
        render::RenderContext::new(instance, device, queue, None, None)
    });
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let (original, component) = crate::parametric_preparation::tests::source();
    let mut snapshot = original.as_ref().clone();
    let mut ids = SequenceIdGenerator::new(999_331);
    let helper = snapshot
        .scene
        .create_entity(&mut ids, None, "Point helper")
        .unwrap();
    snapshot
        .scene
        .set_transform(
            helper,
            SceneTransform {
                translation: [1.5, 1., 1.],
                ..Default::default()
            },
        )
        .unwrap();
    snapshot
        .scene
        .add_component(
            &mut ids,
            helper,
            SceneComponentKind::PointLight(cell_3d::light::PointLight {
                color_linear: [1.; 3],
                intensity_candela: 100.,
                range_meters: None,
            }),
        )
        .unwrap();
    snapshot.projection = cell_3d::projection::project_static_scene(
        &snapshot.scene,
        &snapshot.resources,
        Default::default(),
        &|| false,
    )
    .unwrap();
    let projection = snapshot.projection.clone();
    snapshot.prepared.prepare_generated(&projection).unwrap();
    let snapshot = Arc::new(snapshot);
    let authored = snapshot.scene.clone();
    let mut preview = ScenePreview::default();
    assert!(preview.capture_editor_view().is_err());
    let mut ui = render::UiMeshRenderer::new_with_format(&ctx, wgpu::TextureFormat::Rgba8UnormSrgb);
    let images = ui.external_images_mut();
    let image = ExternalImageId::new();
    let bounds = math::Rect::from_min_max(Vec2::ZERO, Vec2::splat(256.));
    let one_frame = |preview: &mut ScenePreview, images: &mut ExternalImageRegistry| {
        let mut budget = eui_winit::FrameResourceBudget::new(Default::default());
        let mut encoder = ctx.device().create_command_encoder(&Default::default());
        let mut pins = ctx.device_resources().new_frame().unwrap();
        let result = preview.encode(
            &mut UiGpuFrame {
                context: &ctx,
                encoder: &mut encoder,
                pins: &mut pins,
                resources: &mut budget,
                images,
                logical_size: Vec2::splat(256.),
                physical_size: (256, 256),
                scale_factor: 1.,
            },
            image,
            bounds,
            Some(&snapshot),
        );
        let scheduler =
            render::core::upload_scheduler::UploadScheduler::shared(ctx.device_resources())
                .unwrap();
        let pumped = scheduler.pump(budget.begin_upload_pump().unwrap()).unwrap();
        budget
            .finish_upload_pump(
                pumped.staging_bytes,
                pumped.payload_bytes,
                pumped.blocked.is_some(),
            )
            .unwrap();
        ctx.device_resources()
            .submit_tracked(encoder.finish(), pins)
            .unwrap();
        ctx.device()
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(10)),
            })
            .unwrap();
        result.map(drop)
    };
    for _ in 0..32 {
        one_frame(&mut preview, images).unwrap();
        if preview
            .gpu
            .as_ref()
            .is_some_and(|gpu| gpu.presented_projection.draws.len() == 1)
            && !preview.gpu_resources_pending_for_test()
        {
            break;
        }
    }
    assert_eq!(
        preview.gpu.as_ref().unwrap().renderer.stats().draws,
        1,
        "generated Mesh must be accepted by streamed ScenePreview"
    );
    let bytes = read_preview_pixels(&ctx, images.get(image).unwrap().texture());
    let bright = (88..168)
        .flat_map(|y| (88..168).map(move |x| (y * 256 + x) * 4))
        .filter(|&offset| bytes[offset] > 150 && bytes[offset + 1] > 150 && bytes[offset + 2] > 150)
        .count();
    assert!(
        bright > 1000,
        "real generated surface must appear beyond thin grid/gizmo lines, bright ROI pixels={bright}"
    );
    let captured_view = preview.capture_editor_view().unwrap();
    let generation = preview.resource_update_generation();
    let evaluations = preview.scene_evaluations;
    assert!(preview.set_theme(&eui::Theme::light()));
    one_frame(&mut preview, images).unwrap();
    let light = read_preview_pixels(&ctx, images.get(image).unwrap().texture());
    let changed = bytes
        .chunks_exact(4)
        .zip(light.chunks_exact(4))
        .filter(|(a, b)| (0..3).all(|i| b[i].saturating_sub(a[i]) > 60))
        .count();
    assert!(
        changed > 4096,
        "light theme must brighten the sky, changed={changed}"
    );
    let unchanged_surface = (88..168)
        .flat_map(|y| (88..168).map(move |x| (y * 256 + x) * 4))
        .filter(|&offset| {
            (offset..offset + 3).all(|i| bytes[i] > 150 && bytes[i].abs_diff(light[i]) <= 1)
        })
        .count();
    assert!(
        unchanged_surface > bright / 2,
        "theme must preserve the generated surface"
    );
    assert_eq!(preview.resource_update_generation(), generation);
    assert_eq!(preview.scene_evaluations, evaluations);
    assert_eq!(preview.capture_editor_view().unwrap(), captured_view);
    assert_eq!(
        preview.capture_editor_view_for(&snapshot).unwrap(),
        captured_view
    );
    let mut foreign = snapshot.as_ref().clone();
    foreign.scene_asset = cell_id::IdGeneratorExt::generate(&mut SequenceIdGenerator::new(777111));
    assert!(preview.capture_editor_view_for(&foreign).is_err());
    let frame = preview.gpu.as_ref().unwrap().presented_frame.unwrap();
    let helpers = crate::scene_helpers::ProjectedHelpers::new(
        &snapshot.scene,
        &preview.gpu.as_ref().unwrap().presented_projection,
        frame.camera,
        frame.logical_size,
    );
    let helper_point = (0..256)
        .step_by(2)
        .flat_map(|y| {
            (0..256)
                .step_by(2)
                .map(move |x| Vec2::new(x as f32, y as f32))
        })
        .find(|&point| helpers.hit(point) == Some(helper))
        .expect("Point helper has a visible hit target");
    assert_eq!(
        preview
            .pick_helper(Vec2::splat(256.), helper_point)
            .unwrap(),
        Some(helper)
    );
    let placement = preview
        .creation_transform(Vec2::splat(256.), helper_point)
        .unwrap();
    let mesh_point = Vec2::new(140., 145.);
    let picked = preview
        .pick(&snapshot, Vec2::splat(256.), mesh_point)
        .unwrap();
    assert!(picked.nearest().is_some());
    let entity = snapshot.scene.components[&component].entity;
    preview.set_parameter_preview(Some(ParameterPreview {
        project: snapshot.project,
        asset: snapshot.scene_asset,
        project_revision: snapshot.project_revision,
        author_revision: snapshot.author_revision,
        entity,
        component,
        kind: ParametricMesh::Grid(GridMesh {
            x_segments: 512,
            z_segments: 512,
            ..Default::default()
        })
        .into_component(),
    }));
    let large = preview.parameter_preview.as_ref().unwrap().kind.clone();
    assert!(
        preview
            .parametric_preparation
            .prepare(&snapshot, component, &large)
            .unwrap()
            .is_none()
    );
    preview.orbit.rotate(Vec2::new(120., 80.)).unwrap();
    assert_eq!(preview.capture_editor_view().unwrap(), captured_view);
    assert_ne!(preview.orbit, captured_view.observer());
    let resized = Vec2::new(512., 384.);
    let remap = |point: Vec2| Vec2::new(point.x * 2., point.y * 1.5);
    assert_eq!(
        preview.pick_helper(resized, remap(helper_point)).unwrap(),
        Some(helper)
    );
    assert_eq!(
        preview
            .creation_transform(resized, remap(helper_point))
            .unwrap(),
        placement
    );
    let after = preview.pick(&snapshot, resized, remap(mesh_point)).unwrap();
    assert_eq!(
        after.nearest().map(|hit| hit.entity),
        picked.nearest().map(|hit| hit.entity)
    );
    assert_eq!(
        after.nearest().map(|hit| hit.world_position),
        picked.nearest().map(|hit| hit.world_position)
    );
    assert_eq!(snapshot.scene, authored);
    preview.parametric_preparation.cancel();
    assert!(pollster::block_on(scope.pop()).is_none());
}

#[cfg(not(target_arch = "wasm32"))]
fn read_preview_pixels(ctx: &render::RenderContext<'_>, texture: &wgpu::Texture) -> Vec<u8> {
    let mut encoder = ctx.device().create_command_encoder(&Default::default());
    let buffer = ctx.device().create_buffer(&wgpu::BufferDescriptor {
        label: Some("generated ScenePreview pixels"),
        size: 256 * 256 * 4,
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
                bytes_per_row: Some(256 * 4),
                rows_per_image: Some(256),
            },
        },
        wgpu::Extent3d {
            width: 256,
            height: 256,
            depth_or_array_layers: 1,
        },
    );
    ctx.device_resources()
        .submit_tracked(
            encoder.finish(),
            ctx.device_resources().new_frame().unwrap(),
        )
        .unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
    ctx.device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(10)),
        })
        .unwrap();
    rx.recv_timeout(std::time::Duration::from_secs(10))
        .unwrap()
        .unwrap();
    let bytes = buffer
        .slice(..)
        .get_mapped_range()
        .expect("GPU readback range must be mapped")
        .to_vec();
    buffer.unmap();
    bytes
}
