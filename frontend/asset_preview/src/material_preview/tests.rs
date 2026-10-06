use super::*;
use std::collections::BTreeMap;

fn material() -> Arc<AssetResourceSnapshot> {
    let mut ids = SystemIdGenerator;
    let root = geometry::version();
    Arc::new(AssetResourceSnapshot {
        effects: Default::default(),
        project: ids.generate(),
        project_revision: cell_project::ProjectRevision::INITIAL,
        root,
        kind: db::AssetKind::Material,
        models: BTreeMap::new(),
        materials: BTreeMap::from([(
            root,
            Arc::new(MaterialAsset {
                model: MaterialModel::Pbr {
                    base_color: [0.3, 0.5, 0.8, 1.],
                    metallic: 0.2,
                    roughness: 0.4,
                    emissive: [0.; 3],
                    normal_scale: 1.,
                    occlusion_strength: 1.,
                },
                alpha: AlphaMode::Opaque,
                double_sided: false,
                textures: Vec::new(),
            }),
        )]),
        textures: BTreeMap::new(),
        blocks: BTreeMap::new(),
        current_versions: BTreeMap::from([(root.asset, root)]),
        stats: Default::default(),
        demand: cell_3d::display::ResourceDemand::FULL,
        prepared: Default::default(),
    })
}
#[test]
fn cylinder_has_valid_uv_basis_caps_and_outward_winding() {
    let geometry = geometry::cylinder();
    let model = &geometry.model.document;
    model.validate().unwrap();
    AssetDocument::new(AssetData::Model(model.clone()))
        .validate_blob("preview-cylinder", &geometry.bytes)
        .unwrap();
    let primitive = model
        .decode_primitive(&model.meshes[0].primitives[0].id, 1024 * 1024, |_| {
            Some(&geometry.bytes)
        })
        .unwrap();
    assert_eq!(primitive.texcoords.len(), 4);
    assert_eq!(primitive.indices.len(), 64 * 12);
    for (normal, tangent) in primitive
        .normals
        .as_ref()
        .unwrap()
        .iter()
        .zip(primitive.tangents.as_ref().unwrap())
    {
        assert!((normal.iter().map(|v| v * v).sum::<f32>() - 1.).abs() < 1e-5);
        assert!((0..3).map(|i| normal[i] * tangent[i]).sum::<f32>().abs() < 1e-5);
    }
    for triangle in primitive.indices.as_chunks::<3>().0 {
        let a = primitive.positions[triangle[0] as usize];
        let b = primitive.positions[triangle[1] as usize];
        let c = primitive.positions[triangle[2] as usize];
        let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let ac = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let cross = [
            ab[1] * ac[2] - ab[2] * ac[1],
            ab[2] * ac[0] - ab[0] * ac[2],
            ab[0] * ac[1] - ab[1] * ac[0],
        ];
        let normal = primitive.normals.as_ref().unwrap()[triangle[0] as usize];
        assert!((0..3).map(|i| cross[i] * normal[i]).sum::<f32>() > 0.);
    }
}
#[test]
fn studio_floor_is_neutral_and_camera_fits_subject_only() {
    let material = material();
    let studio = StudioSource::new(&material, None, PreviewShape::Sphere, true).unwrap();
    assert_eq!(studio.projection.draws.len(), 2);
    assert_eq!(
        studio.subject_bounds,
        Some(WorldBounds {
            min: [-1.; 3],
            max: [1.; 3]
        })
    );
    assert_eq!(studio.projection.bounds, studio.subject_bounds);
    assert_eq!(
        studio.projection.draws[0].material.unwrap().asset,
        material.root.asset
    );
    assert_eq!(
        studio.projection.draws[1].material.unwrap().asset,
        studio.neutral.version.asset
    );
    assert_eq!(
        studio.projection.draws[1].geometry.model,
        studio.projection.model
    );
    studio.geometry.model.document.validate().unwrap();
    for block in &studio.geometry.model.document.blocks {
        assert_eq!(studio.block(block).unwrap().len() as u64, block.len);
    }
    let no_floor = StudioSource::new(&material, None, PreviewShape::Cylinder, false).unwrap();
    assert_eq!(no_floor.projection.draws.len(), 1);
}
#[test]
fn custom_model_keeps_node_transform_and_uses_selected_material() {
    let material = material();
    let mut geometry = geometry::cylinder();
    geometry.model.document.nodes[0].transform.translation = [5., 3., -2.];
    geometry.model.document.nodes[0].transform.scale = [2., 1., 0.5];
    let original =
        project_static_model(&geometry.model, ProjectionLimits::default(), &|| false).unwrap();
    let mut model = material.as_ref().clone();
    model.kind = db::AssetKind::Model;
    model.root = geometry.model.version;
    model
        .models
        .insert(model.root, Arc::new(geometry.model.document.clone()));
    model.blocks.insert(
        geometry.model.document.blocks[0].blob,
        geometry.bytes.clone(),
    );
    let model = Arc::new(model);
    validate_sources(&material, Some(&model), PreviewShape::Model).unwrap();
    let studio = StudioSource::new(&material, Some(&model), PreviewShape::Model, true).unwrap();
    assert_eq!(studio.projection.draws[0].world, original.draws[0].world);
    assert_eq!(studio.subject_bounds, original.bounds);
    assert_eq!(
        studio.projection.draws[0].material.unwrap().revision,
        Some(material.root.revision)
    );
    assert_eq!(
        model.models[&model.root].nodes[0].transform.translation,
        [5., 3., -2.]
    );
    let mut wrong = model.as_ref().clone();
    wrong.project = SystemIdGenerator.generate();
    assert!(validate_sources(&material, Some(&Arc::new(wrong)), PreviewShape::Model).is_err());
    let wrong_pin = AssetRef {
        asset: material.root.asset,
        revision: Some(SystemIdGenerator.generate()),
    };
    assert!(studio.resolve(&wrong_pin).is_none());
}
#[test]
fn target_budget_keeps_aspect_and_rejects_nonfinite_sizes() {
    assert_eq!(
        target_size(Vec2::new(3000., 1500.), 2., 8192).unwrap(),
        (2048, 1024)
    );
    assert_eq!(
        target_size(Vec2::new(1000., 500.), 2., 1024).unwrap(),
        (1024, 512)
    );
    assert!(target_size(Vec2::new(f32::NAN, 500.), 2., 8192).is_err());
    assert!(target_size(Vec2::new(100., 500.), f32::INFINITY, 8192).is_err());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires a real GPU adapter; explicit material studio acceptance"]
fn gpu_studio_renders_shapes_floor_reuses_target_and_clears_failed_image() {
    let context = pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .expect("material studio GPU adapter");
        eprintln!("material studio GPU: {:?}", adapter.get_info());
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
    let mut ui =
        render::UiMeshRenderer::new_with_format(&context, wgpu::TextureFormat::Rgba8UnormSrgb);
    let images = ui.external_images_mut();
    let image_id = ExternalImageId::new();
    let mut preview = MaterialPreview::default();
    let material = material();
    let render = |preview: &mut MaterialPreview,
                  images: &mut render::ui::external_image::ExternalImageRegistry| {
        const EDGE: u32 = 192;
        crate::preview_resource_frame::settle(&context, images, |frame| {
            preview.encode(
                frame,
                image_id,
                Rect::from_min_max(Vec2::ZERO, Vec2::splat(EDGE as f32)),
                Some(&material),
                None,
            )?;
            Ok(preview
                .gpu
                .as_ref()
                .is_some_and(|g| !g.renderer.streamed_status().pending)
                && !preview.budget_deferred())
        });
        let mut encoder = context.device().create_command_encoder(&Default::default());
        let mut pins = context.device_resources().new_frame().unwrap();
        let mut frame = UiGpuFrame {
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
        };
        preview
            .encode(
                &mut frame,
                image_id,
                Rect::from_min_max(Vec2::ZERO, Vec2::splat(EDGE as f32)),
                Some(&material),
                None,
            )
            .unwrap();
        let target = frame.images.get(image_id).unwrap().clone();
        let buffer = context.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("studio-test-readback"),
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
                timeout: Some(std::time::Duration::from_secs(15)),
            })
            .unwrap();
        receiver
            .recv_timeout(std::time::Duration::from_secs(15))
            .unwrap()
            .unwrap();
        let pixels = buffer
            .slice(..)
            .get_mapped_range()
            .expect("GPU readback range must be mapped")
            .to_vec();
        buffer.unmap();
        assert!(pixels.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
        (target, pixels)
    };
    let (target, sphere) = render(&mut preview, images);
    assert!(Arc::ptr_eq(
        &preview.gpu.as_ref().unwrap().device,
        &context.shared_device()
    ));
    let (same_target, same_pixels) = render(&mut preview, images);
    assert!(Arc::ptr_eq(&target, &same_target));
    assert_eq!(sphere, same_pixels);
    preview.set_shape(PreviewShape::Cylinder);
    let (_, cylinder) = render(&mut preview, images);
    preview.set_ground(false);
    let (_, no_floor) = render(&mut preview, images);
    let changed = |a: &[u8], b: &[u8]| {
        a.as_chunks::<4>()
            .0
            .iter()
            .zip(b.as_chunks::<4>().0)
            .filter(|(a, b)| (0..3).any(|i| a[i].abs_diff(b[i]) > 12))
            .count()
    };
    assert!(
        changed(&sphere, &cylinder) > 500,
        "sphere and cylinder should have distinct silhouettes"
    );
    assert!(
        changed(&cylinder, &no_floor) > 500,
        "actual ground geometry must alter visible pixels"
    );
    for (name, pixels) in [
        ("sphere", sphere),
        ("cylinder", cylinder),
        ("no-floor", no_floor),
    ] {
        image::save_buffer(
            format!("/tmp/cell-material-studio-{name}.png"),
            &pixels,
            192,
            192,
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
        logical_size: Vec2::splat(192.),
        physical_size: (192, 192),
        scale_factor: 1.,
    };
    assert!(
        preview
            .encode(
                &mut frame,
                image_id,
                Rect::from_min_max(Vec2::ZERO, Vec2::splat(192.)),
                None,
                None
            )
            .is_err()
    );
    assert!(frame.images.get(image_id).is_none());
    assert!(preview.gpu.is_none());
}
