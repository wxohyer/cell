use super::*;

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn author_parameters_render_true_base_without_a_complete_owner_or_texture_access() {
    let (_, proof, lease) = crate::material_overlay::author_tests::fixture(true);
    let anchor = proof.anchor();
    let before = anchor.material().as_ref().clone();
    let reference = before.textures[0].texture;
    let version = proof.resolve_texture(reference).unwrap();
    let block = proof.resources().textures[&version].blocks[0].clone();
    let complete_owner = Arc::downgrade(&proof);
    drop(proof);
    assert!(complete_owner.upgrade().is_none());

    let source = MaterialPreviewSource::AuthorParameters(anchor.clone());
    source.validate().unwrap();
    assert!(source.snapshot_resources().is_none());
    assert_eq!(source.project(), anchor.key().project);
    assert_eq!(source.project_revision(), anchor.key().project_revision);
    assert_eq!(source.material_asset(), anchor.key().asset);
    let mut cache = StudioCache::default();
    let first = cache
        .prepare_source(&source, None, PreviewShape::Sphere, true, None, Some(lease))
        .unwrap();
    assert_eq!(
        first.display_material.model.base_parameters(),
        before.model.base_parameters()
    );
    assert_eq!(first.display_material.alpha, before.alpha);
    assert_eq!(first.display_material.double_sided, before.double_sided);
    assert!(first.display_material.textures.is_empty());
    assert!(first.resolve(&reference).is_none());
    assert!(first.texture(version).is_none());
    assert!(first.decoded_mips(version).is_none());
    assert!(first.block(&block).is_none());
    assert!(!first.geometry.projection.draws.is_empty());
    let geometry = first.geometry.clone();
    let version = first.display_version;
    let unchanged = cache
        .prepare_source(&source, None, PreviewShape::Sphere, true, None, Some(lease))
        .unwrap();
    assert!(Arc::ptr_eq(&geometry, &unchanged.geometry));
    assert_eq!(unchanged.display_version, version);
    assert_eq!(cache.builds, 1);
    assert_eq!(
        anchor.material().as_ref(),
        &before,
        "author bindings and metadata stay intact"
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn author_parameters_promotes_to_complete_textures_with_shared_metadata_and_geometry() {
    let (_, proof, lease) = crate::material_overlay::author_tests::fixture(true);
    let anchor = proof.anchor();
    assert!(Arc::ptr_eq(anchor.material(), proof.material()));
    let before = proof.material().as_ref().clone();
    let reference = before.textures[0].texture;
    let texture = proof.resolve_texture(reference).unwrap();
    let parameters = MaterialPreviewSource::AuthorParameters(anchor);
    let complete = MaterialPreviewSource::Author(proof.clone());
    let mut cache = StudioCache::default();
    let first = cache
        .prepare_source(
            &parameters,
            None,
            PreviewShape::Sphere,
            true,
            None,
            Some(lease),
        )
        .unwrap();
    let base_version = first.display_version;
    let geometry = first.geometry.clone();
    assert!(first.display_material.textures.is_empty());
    let promoted = cache
        .prepare_source(
            &complete,
            None,
            PreviewShape::Sphere,
            true,
            None,
            Some(lease),
        )
        .unwrap();
    assert_eq!(promoted.display_material, &before);
    assert_eq!(promoted.resolve(&reference), Some(texture));
    assert!(promoted.decoded_mips(texture).is_some());
    assert_ne!(promoted.display_version, base_version);
    assert!(Arc::ptr_eq(&geometry, &promoted.geometry));
    let returned = cache
        .prepare_source(
            &parameters,
            None,
            PreviewShape::Sphere,
            true,
            None,
            Some(lease),
        )
        .unwrap();
    assert!(returned.display_material.textures.is_empty());
    assert!(returned.resolve(&reference).is_none());
    assert!(Arc::ptr_eq(&geometry, &returned.geometry));
    let qualification =
        crate::material_overlay::QualifiedMaterialAuthor::from_author_snapshot(&proof, lease)
            .unwrap();
    let candidate = crate::material_overlay::author_tests::candidate(&proof);
    let overlay = qualification
        .overlay_author(&candidate, proof.key())
        .unwrap();
    assert!(
        cache
            .prepare_source(
                &parameters,
                None,
                PreviewShape::Sphere,
                true,
                Some(&overlay),
                Some(lease)
            )
            .is_err(),
        "a complete overlay cannot borrow the parameter-only source"
    );
    assert_eq!(cache.builds, 1);
    assert_eq!(proof.material().as_ref(), &before);
}

#[test]
fn author_parameter_display_is_explicit_about_base_only_and_rejects_gpu_overflow() {
    let data = material();
    let mut author = data.materials[&data.root].as_ref().clone();
    let MaterialModel::Pbr { extensions, .. } = &mut author.model else {
        unreachable!()
    };
    extensions.ior = 1.7;
    let before = author.clone();
    let display = author_parameter_display(&author).unwrap();
    assert_eq!(
        display.model.base_parameters(),
        author.model.base_parameters()
    );
    let MaterialModel::Pbr { extensions, .. } = display.model else {
        unreachable!()
    };
    assert_eq!(extensions, PbrExtensions::NEUTRAL);
    assert_eq!(author, before);
    let MaterialModel::Pbr { emissive, .. } = &mut author.model else {
        unreachable!()
    };
    emissive[0] = f64::MAX;
    assert!(author_parameter_display(&author).is_err());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn author_studio_uses_complete_texture_closure_and_scalar_cancel_reuses_geometry_and_mips() {
    use crate::material_overlay::{MaterialPreviewSourceKind, QualifiedMaterialAuthor};
    let (saved, proof, lease) = crate::material_overlay::author_tests::fixture(true);
    let source = MaterialPreviewSource::Author(proof.clone());
    let qualification = QualifiedMaterialAuthor::from_author_snapshot(&proof, lease).unwrap();
    let author = crate::material_overlay::author_tests::candidate(&proof);
    let accepted = qualification.overlay_author(&author, proof.key()).unwrap();
    let reference = proof.material().textures[0].texture;
    let version = proof.resolve_texture(reference).unwrap();
    let mut cache = StudioCache::default();
    let first = cache
        .prepare_inner(
            proof.resources(),
            None,
            PreviewShape::Sphere,
            true,
            Some(&accepted),
            Some(lease),
            Some(&source),
        )
        .unwrap();
    let geometry = first.geometry.clone();
    let mips = first.decoded_mips(version).unwrap();
    assert_eq!(first.resolve(&reference), Some(version));
    assert_eq!(first.display_material, proof.material().as_ref());
    let mut draft = author.clone();
    draft.kind = MaterialPreviewSourceKind::Draft;
    draft.generation += 1;
    draft.parameters.base_color = [0.05, 0.9, 0.05, 1.];
    let update = qualification.overlay_author(&draft, proof.key()).unwrap();
    let next = cache
        .prepare_inner(
            proof.resources(),
            None,
            PreviewShape::Sphere,
            true,
            Some(&update),
            Some(lease),
            Some(&source),
        )
        .unwrap();
    assert!(Arc::ptr_eq(&geometry, &next.geometry));
    assert!(Arc::ptr_eq(&mips, &next.decoded_mips(version).unwrap()));
    assert_eq!(next.display_material.textures, proof.material().textures);
    assert_eq!(next.display_material.alpha, proof.material().alpha);
    let cancel = cache
        .prepare_inner(
            proof.resources(),
            None,
            PreviewShape::Sphere,
            true,
            Some(&accepted),
            Some(lease),
            Some(&source),
        )
        .unwrap();
    assert_eq!(cancel.display_material, proof.material().as_ref());
    assert!(Arc::ptr_eq(&geometry, &cancel.geometry));
    assert!(
        cache
            .prepare_inner(
                &saved,
                None,
                PreviewShape::Sphere,
                true,
                Some(&accepted),
                Some(lease),
                Some(&source)
            )
            .is_err()
    );
    assert_eq!(cache.builds, 1);
    let mut wrong_model = (*proof.resources().as_ref()).clone();
    let geometry = geometry::cylinder();
    wrong_model.kind = db::AssetKind::Model;
    wrong_model.root = geometry.model.version;
    wrong_model
        .models
        .insert(wrong_model.root, Arc::new(geometry.model.document));
    assert!(
        MaterialPreviewInput {
            source: source.clone(),
            model: Some(Arc::new(wrong_model.clone()))
        }
        .validate()
        .is_ok()
    );
    wrong_model.project_revision =
        cell_project::ProjectRevision::new(proof.key().project_revision.value() + 1);
    assert!(
        MaterialPreviewInput {
            source: source.clone(),
            model: Some(Arc::new(wrong_model.clone()))
        }
        .validate()
        .is_err()
    );
    wrong_model.project_revision = proof.key().project_revision;
    wrong_model.project = SystemIdGenerator.generate();
    assert!(
        MaterialPreviewInput {
            source,
            model: Some(Arc::new(wrong_model))
        }
        .validate()
        .is_err()
    );
}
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
                    extensions: cell_3d::asset::PbrExtensions::NEUTRAL,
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
    assert_eq!(studio.geometry.projection.draws.len(), 2);
    assert_eq!(
        studio.geometry.subject_bounds,
        Some(WorldBounds {
            min: [-1.; 3],
            max: [1.; 3]
        })
    );
    assert_eq!(
        studio.geometry.projection.bounds,
        studio.geometry.subject_bounds
    );
    assert_eq!(
        studio.geometry.projection.draws[0].material.unwrap().asset,
        studio.geometry.subject_material.asset
    );
    assert_eq!(
        studio.geometry.projection.draws[1].material.unwrap().asset,
        studio.geometry.neutral.version.asset
    );
    assert_eq!(
        studio.geometry.projection.draws[1].geometry.model,
        studio.geometry.projection.model
    );
    studio.geometry.geometry.model.document.validate().unwrap();
    for block in &studio.geometry.geometry.model.document.blocks {
        assert_eq!(studio.block(block).unwrap().len() as u64, block.len);
    }
    let no_floor = StudioSource::new(&material, None, PreviewShape::Cylinder, false).unwrap();
    assert_eq!(no_floor.geometry.projection.draws.len(), 1);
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
    assert_eq!(
        studio.geometry.projection.draws[0].world,
        original.draws[0].world
    );
    assert_eq!(studio.geometry.subject_bounds, original.bounds);
    assert_eq!(
        studio.geometry.projection.draws[0]
            .material
            .unwrap()
            .revision,
        Some(studio.geometry.subject_material.revision)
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

#[test]
fn hundred_draft_updates_reuse_geometry_projection_metadata_and_verified_texels() {
    use crate::material_overlay::{MaterialPreviewSourceKind, QualifiedMaterialAuthor};
    let (base, author, lease) = crate::material_overlay::tests::fixture();
    let qualified = QualifiedMaterialAuthor::new(&base, &author, lease).unwrap();
    let mut candidate = crate::material_overlay::tests::candidate(&author);
    candidate.kind = MaterialPreviewSourceKind::Draft;
    let mut cache = StudioCache::default();
    let mut first_geometry = None;
    let mut first_proof = None;
    let mut texture_allocation = None;
    let tex = base.materials[&base.root].textures[0].texture;
    let version = base.texture_version(tex).unwrap();
    let mips = base
        .prepared
        .mips(version, &base.textures[&version])
        .unwrap();
    let pixels = base.blocks.values().next().unwrap().clone();
    for n in 0..100 {
        candidate.generation += 1;
        candidate.parameters.roughness = n as f64 / 100.;
        let overlay = qualified.overlay(&candidate).unwrap();
        let studio = cache
            .prepare(
                &base,
                None,
                PreviewShape::Sphere,
                true,
                Some(&overlay),
                Some(lease),
            )
            .unwrap();
        if let Some(geometry) = &first_geometry {
            assert!(Arc::ptr_eq(geometry, &studio.geometry));
        } else {
            first_geometry = Some(studio.geometry.clone());
        }
        let primitive = &studio.geometry.projection.draws[0].geometry;
        let proof = studio.decoded_primitive(primitive).unwrap();
        if let Some(first) = &first_proof {
            assert!(Arc::ptr_eq(first, &proof));
        } else {
            first_proof = Some(proof);
        }
        let allocation = studio.display_material.textures.as_ptr();
        if let Some(first) = texture_allocation {
            assert_eq!(first, allocation);
        } else {
            texture_allocation = Some(allocation);
        }
        assert_eq!(
            studio.display_material.model.base_parameters(),
            Some(candidate.parameters)
        );
        assert_eq!(
            studio.display_material.textures,
            base.materials[&base.root].textures
        );
        assert!(Arc::ptr_eq(&studio.decoded_mips(version).unwrap(), &mips));
        assert!(Arc::ptr_eq(base.blocks.values().next().unwrap(), &pixels));
        assert_eq!(
            studio.geometry.projection.draws[1].material.unwrap().asset,
            studio.geometry.neutral.version.asset
        );
        assert_ne!(studio.geometry.subject_material.asset, base.root.asset);
    }
    assert_eq!(cache.builds, 1);
    let AssetData::Material(original) = AssetDocument::decode(&author.document.bytes).unwrap().data
    else {
        panic!()
    };
    assert_eq!(base.materials[&base.root].model, original.model);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn complete_draft_display_versions_never_alias_explicit_old_pins() {
    let fixture = crate::material_overlay::draft_tests::fixture();
    let source = fixture.source();
    let mut cache = StudioCache::default();
    let overlay = fixture.overlay(&fixture.candidate).unwrap();
    let (first, geometry) = {
        let studio = cache
            .prepare_source(
                &source,
                None,
                PreviewShape::Sphere,
                true,
                Some(&overlay),
                Some(fixture.lease),
            )
            .unwrap();
        assert_eq!(
            studio.resolve(&AssetRef {
                asset: studio.display_version.asset,
                revision: Some(studio.display_version.revision)
            }),
            Some(studio.display_version)
        );
        assert!(
            studio
                .resolve(&AssetRef {
                    asset: studio.geometry.subject_material.asset,
                    revision: Some(studio.geometry.subject_material.revision)
                })
                .is_none()
        );
        assert!(studio.material(studio.display_version).is_some());
        (studio.display_version, studio.geometry.clone())
    };
    let mut changed = fixture.candidate.clone();
    changed.generation += 1;
    changed.definition.base.roughness = 0.72;
    let overlay = fixture.overlay(&changed).unwrap();
    let next = cache
        .prepare_source(
            &source,
            None,
            PreviewShape::Sphere,
            true,
            Some(&overlay),
            Some(fixture.lease),
        )
        .unwrap();
    assert_eq!(first.asset, next.display_version.asset);
    assert_ne!(first.revision, next.display_version.revision);
    assert!(
        next.resolve(&AssetRef {
            asset: first.asset,
            revision: Some(first.revision)
        })
        .is_none()
    );
    assert!(Arc::ptr_eq(&geometry, &next.geometry));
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
            std::env::temp_dir().join(format!("cell-material-studio-{name}.png")),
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

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires serial real GPU acceptance; root executes after HDR GPU work"]
fn gpu_material_overlay_saved_draft_cancel_dirty_author_and_retirement() {
    use crate::material_overlay::{MaterialPreviewSourceKind, QualifiedMaterialAuthor};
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
    let scope = context
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let mut ui =
        render::UiMeshRenderer::new_with_format(&context, wgpu::TextureFormat::Rgba8UnormSrgb);
    let images = ui.external_images_mut();
    let image_id = ExternalImageId::new();
    let mut preview = MaterialPreview::default();
    let (material, author, lease) = crate::material_overlay::tests::fixture();
    let qualified = QualifiedMaterialAuthor::new(&material, &author, lease).unwrap();
    let mut candidate = crate::material_overlay::tests::candidate(&author);
    let render = |preview: &mut MaterialPreview,
                  images: &mut render::ui::external_image::ExternalImageRegistry,
                  material: &Arc<AssetResourceSnapshot>| {
        const EDGE: u32 = 192;
        crate::preview_resource_frame::settle(&context, images, |frame| {
            preview.encode(
                frame,
                image_id,
                Rect::from_min_max(Vec2::ZERO, Vec2::splat(EDGE as f32)),
                Some(material),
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
                Some(material),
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
    let (_, saved_pixels) = render(&mut preview, images, &material);
    let original_geometry = preview.studio.geometry.as_ref().unwrap().clone();
    let reference = material.materials[&material.root].textures[0].texture;
    let texture_version = material.texture_version(reference).unwrap();
    let original_mips = material
        .prepared
        .mips(texture_version, &material.textures[&texture_version])
        .unwrap();
    candidate.kind = MaterialPreviewSourceKind::Draft;
    candidate.generation += 1;
    let PbrBaseParameters {
        base_color,
        metallic,
        roughness,
        emissive,
        ..
    } = &mut candidate.parameters;
    *base_color = [0.05, 0.8, 0.1, 1.];
    *metallic = 0.7;
    *roughness = 0.9;
    *emissive = [0., 3., 0.];
    preview
        .set_material_overlay(lease, Some(qualified.overlay(&candidate).unwrap()))
        .unwrap();
    let (_, draft_pixels) = render(&mut preview, images, &material);
    let changed = saved_pixels
        .as_chunks::<4>()
        .0
        .iter()
        .zip(draft_pixels.as_chunks::<4>().0)
        .filter(|(a, b)| (0..3).any(|i| a[i].abs_diff(b[i]) > 12))
        .count();
    assert!(
        changed > 500,
        "Draft must change actual rendered pixels, changed={changed}"
    );
    assert!(Arc::ptr_eq(
        &original_geometry,
        preview.studio.geometry.as_ref().unwrap()
    ));
    assert!(Arc::ptr_eq(
        &original_mips,
        &material
            .prepared
            .mips(texture_version, &material.textures[&texture_version])
            .unwrap()
    ));
    let restored_candidate = crate::material_overlay::tests::candidate(&author);
    preview
        .set_material_overlay(lease, Some(qualified.overlay(&restored_candidate).unwrap()))
        .unwrap();
    let (_, cancelled_pixels) = render(&mut preview, images, &material);
    assert_eq!(
        cancelled_pixels, saved_pixels,
        "Cancel returns the authoritative material"
    );
    // A new Project author revision with the same saved resource closure. This
    // fixture only changes the read scope and author parameters, never the saved
    // MaterialAsset, AssetRevisionId, texture pin, bytes or VerifiedTextureMips.
    let mut next_author = author.clone();
    next_author.project_revision =
        cell_project::ProjectRevision::new(author.project_revision.value() + 1);
    next_author.document.revision += 1;
    let mut document = AssetDocument::decode(&next_author.document.bytes).unwrap();
    let AssetData::Material(value) = &mut document.data else {
        panic!()
    };
    value
        .model
        .apply_base_parameters(candidate.parameters)
        .unwrap();
    next_author.document.bytes = Arc::new(document.encode().unwrap()).into();
    next_author.document.dirty = true;
    let mut next_scope = material.as_ref().clone();
    next_scope.project_revision = next_author.project_revision;
    let next_scope = Arc::new(next_scope);
    let next_qualified = QualifiedMaterialAuthor::new(&next_scope, &next_author, lease).unwrap();
    let dirty_candidate = crate::material_overlay::tests::candidate(&next_author);
    preview
        .set_material_overlay(
            lease,
            Some(next_qualified.overlay(&dirty_candidate).unwrap()),
        )
        .unwrap();
    let (_, dirty_pixels) = render(&mut preview, images, &next_scope);
    assert_eq!(
        dirty_pixels, draft_pixels,
        "Accepted unsaved author values must retain the rendered material"
    );
    assert_eq!(preview.geometry_build_count(), 1);
    assert!(Arc::ptr_eq(
        &original_geometry,
        preview.studio.geometry.as_ref().unwrap()
    ));
    let mut encoder = context.device().create_command_encoder(&Default::default());
    let mut pins = context.device_resources().new_frame().unwrap();
    let mut resources = render::core::frame_resources::FrameResourceBudget::new(Default::default());
    {
        let mut frame = UiGpuFrame {
            resources: &mut resources,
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
                    Some(&material),
                    None
                )
                .is_err(),
            "old base scope cannot render the new author overlay"
        );
        assert!(frame.images.get(image_id).is_none());
    }
    // Reestablish the valid dirty Author image, then independently invalidate
    // its view lease. This must clear that image rather than render Saved.
    render(&mut preview, images, &next_scope);
    assert!(
        preview
            .set_material_overlay(
                crate::material_overlay::MaterialPreviewLease {
                    view_generation: 99,
                    ..lease
                },
                Some(next_qualified.overlay(&dirty_candidate).unwrap())
            )
            .is_err()
    );
    let mut lease_encoder = context.device().create_command_encoder(&Default::default());
    let mut lease_pins = context.device_resources().new_frame().unwrap();
    let mut lease_budget =
        render::core::frame_resources::FrameResourceBudget::new(Default::default());
    let mut lease_frame = UiGpuFrame {
        resources: &mut lease_budget,
        context: &context,
        encoder: &mut lease_encoder,
        pins: &mut lease_pins,
        images,
        logical_size: Vec2::splat(192.),
        physical_size: (192, 192),
        scale_factor: 1.,
    };
    assert!(
        preview
            .encode(
                &mut lease_frame,
                image_id,
                Rect::from_min_max(Vec2::ZERO, Vec2::splat(192.)),
                Some(&next_scope),
                None
            )
            .is_err()
    );
    assert!(lease_frame.images.get(image_id).is_none());
    assert!(
        pollster::block_on(scope.pop()).is_none(),
        "render validation scope must remain clean"
    );
    let output = std::env::var("CELL_MATERIAL_OVERLAY_OUTPUT")
        .expect("set task artifact directory for serial GPU acceptance");
    std::fs::create_dir_all(&output).unwrap();
    for (name, pixels) in [
        ("saved", saved_pixels),
        ("draft", draft_pixels),
        ("cancel-author", cancelled_pixels),
        ("dirty-author", dirty_pixels),
    ] {
        image::save_buffer(
            std::path::Path::new(&output).join(format!("{name}.png")),
            &pixels,
            192,
            192,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
}

#[test]
fn draft_cache_preserves_author_extensions_and_restores_saved_model() {
    use crate::material_overlay::{MaterialPreviewSourceKind, QualifiedMaterialAuthor};
    let (base, mut author, lease) = crate::material_overlay::tests::fixture();
    let mut document = AssetDocument::decode(&author.document.bytes).unwrap();
    let AssetData::Material(m) = &mut document.data else {
        panic!()
    };
    let MaterialModel::Pbr { extensions, .. } = &mut m.model else {
        panic!()
    };
    *extensions = PbrExtensions {
        ior: 0.,
        specular_weight: 0.2,
        specular_color: [2., 3., 4.],
        ..Default::default()
    };
    let expected = *extensions;
    author.document.bytes = Arc::new(document.encode().unwrap()).into();
    let qualified = QualifiedMaterialAuthor::new(&base, &author, lease).unwrap();
    let mut candidate = crate::material_overlay::tests::candidate(&author);
    candidate.kind = MaterialPreviewSourceKind::Draft;
    let mut cache = StudioCache::default();
    for n in 0..10 {
        candidate.parameters.roughness = n as f64 / 10.;
        let overlay = qualified.overlay(&candidate).unwrap();
        let studio = cache
            .prepare(
                &base,
                None,
                PreviewShape::Sphere,
                true,
                Some(&overlay),
                Some(lease),
            )
            .unwrap();
        assert!(
            matches!(studio.display_material.model,MaterialModel::Pbr {extensions,..} if extensions==expected)
        );
        assert_eq!(
            studio.display_material.model.base_parameters(),
            Some(candidate.parameters)
        );
        assert!(studio.display_material.requires_pbr_extensions());
    }
    let restored = cache
        .prepare(&base, None, PreviewShape::Sphere, true, None, None)
        .unwrap();
    assert_eq!(
        restored.display_material.model,
        base.materials[&base.root].model
    );
}
