use super::*;
use crate::material_overlay::QualifiedMaterialAuthor;
#[test]
#[ignore = "requires serial actual Metal; optional CELL_MATERIAL_DRAFT_OUTPUT artifacts"]
fn gpu_complete_draft_texture_alpha_ds_uv_cancel_and_material_only_counters() {
    let context = pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .unwrap();
        eprintln!("complete Draft GPU: {:?}", adapter.get_info());
        assert_eq!(adapter.get_info().backend, wgpu::Backend::Metal);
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
    let f = crate::material_overlay::draft_tests::fixture();
    let lease = f.lease;
    let author_input = MaterialPreviewInput {
        source: MaterialPreviewSource::Author(f.author.clone()),
        model: None,
    };
    let draft_input = MaterialPreviewInput {
        source: f.source(),
        model: None,
    };
    let qualification = QualifiedMaterialAuthor::from_author_snapshot(&f.author, lease).unwrap();
    let accepted = qualification
        .overlay_author(
            &crate::material_overlay::author_tests::candidate(&f.author),
            f.author.key(),
        )
        .unwrap();
    let render = |preview: &mut MaterialPreview,
                  images: &mut render::ui::external_image::ExternalImageRegistry,
                  input: &MaterialPreviewInput| {
        const EDGE: u32 = 192;
        crate::preview_resource_frame::settle(&context, images, |frame| {
            preview.encode_source(
                frame,
                image_id,
                Rect::from_min_max(Vec2::ZERO, Vec2::splat(EDGE as f32)),
                input,
                lease,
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
            .encode_source(
                &mut frame,
                image_id,
                Rect::from_min_max(Vec2::ZERO, Vec2::splat(EDGE as f32)),
                input,
                lease,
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

    let changed = |a: &[u8], b: &[u8]| {
        a.as_chunks::<4>()
            .0
            .iter()
            .zip(b.as_chunks::<4>().0.iter())
            .filter(|(a, b)| (0..3).any(|i| a[i].abs_diff(b[i]) > 8))
            .count()
    };
    preview
        .set_material_overlay(lease, Some(accepted.clone()))
        .unwrap();
    let (_, author_pixels) = render(&mut preview, images, &author_input);
    preview
        .set_material_overlay(lease, Some(f.overlay(&f.candidate).unwrap()))
        .unwrap();
    let (_, draft_pixels) = render(&mut preview, images, &draft_input);
    let texture_changed = changed(&author_pixels, &draft_pixels);
    assert!(
        texture_changed > 500,
        "new actual texture pixels: {texture_changed}"
    );
    let geometry = preview.studio.geometry.as_ref().unwrap().clone();
    let stats_before = preview.gpu.as_ref().unwrap().renderer.preparation_stats();
    let mut scalar = f.candidate.clone();
    let mut scalar_pixels = vec![];
    for n in 0..100 {
        scalar.generation = 3 + n;
        scalar.definition.base.roughness = 0.1 + n as f64 * 0.008;
        preview
            .set_material_overlay(lease, Some(f.overlay(&scalar).unwrap()))
            .unwrap();
        scalar_pixels = render(&mut preview, images, &draft_input).1;
        assert!(Arc::ptr_eq(
            &geometry,
            preview.studio.geometry.as_ref().unwrap()
        ));
    }
    let stats_scalar = preview.gpu.as_ref().unwrap().renderer.preparation_stats();
    assert_eq!(
        stats_scalar.preparation_calls,
        stats_before.preparation_calls
    );
    assert_eq!(
        stats_scalar.full_draws_examined,
        stats_before.full_draws_examined
    );
    assert_eq!(
        stats_scalar.model_metadata_validations,
        stats_before.model_metadata_validations
    );
    assert_eq!(
        stats_scalar.geometry_fingerprints,
        stats_before.geometry_fingerprints
    );
    assert_eq!(
        stats_scalar.decoded_source_queries,
        stats_before.decoded_source_queries
    );
    assert_eq!(
        stats_scalar.texture_fingerprints,
        stats_before.texture_fingerprints
    );
    assert!(stats_scalar.material_only_calls >= stats_before.material_only_calls + 100);
    preview
        .set_material_overlay(lease, Some(f.overlay(&f.candidate).unwrap()))
        .unwrap();
    assert_eq!(
        render(&mut preview, images, &draft_input).1,
        draft_pixels,
        "restore same Draft is pixel exact"
    );
    let mut blend = f.candidate.clone();
    blend.generation = 200;
    blend.definition.base.base_color[3] = 0.25;
    blend.definition.alpha = AlphaMode::Blend;
    preview
        .set_material_overlay(lease, Some(f.overlay(&blend).unwrap()))
        .unwrap();
    let (_, blend_pixels) = render(&mut preview, images, &draft_input);
    let mut mask = blend.clone();
    mask.generation += 1;
    mask.definition.alpha = AlphaMode::Mask { cutoff: 0.75 };
    preview
        .set_material_overlay(lease, Some(f.overlay(&mask).unwrap()))
        .unwrap();
    let (_, mask_pixels) = render(&mut preview, images, &draft_input);
    assert!(
        changed(&blend_pixels, &mask_pixels) > 200,
        "blend/mask must produce actual different pixels"
    );
    let mut uv = f.candidate.clone();
    uv.generation = 300;
    uv.definition.textures[0].transform.offset[0] = 0.45;
    uv.definition.textures[0].sampler.mag = FilterMode::Nearest;
    preview
        .set_material_overlay(lease, Some(f.overlay(&uv).unwrap()))
        .unwrap();
    let (_, uv_pixels) = render(&mut preview, images, &draft_input);
    let uv_changed = changed(&draft_pixels, &uv_pixels);
    assert!(
        uv_changed > 200,
        "patterned texture UV change: {uv_changed}"
    );
    let stats_uv = preview.gpu.as_ref().unwrap().renderer.preparation_stats();
    assert_eq!(
        stats_uv.full_draws_examined,
        stats_before.full_draws_examined
    );
    assert_eq!(
        stats_uv.geometry_fingerprints,
        stats_before.geometry_fingerprints
    );
    // Resolve may reuse an unchanged version's closed texture key without
    // hashing it again. Changed UV pixels + no full preparation prove the
    // binding replacement; Retain would reject this changed binding signature.
    assert!(stats_uv.material_only_calls > stats_scalar.material_only_calls);
    let outside = preview.orbit;
    preview.orbit.zoom(1000.).unwrap();
    preview
        .set_material_overlay(lease, Some(f.overlay(&f.candidate).unwrap()))
        .unwrap();
    let (_, single_inside) = render(&mut preview, images, &draft_input);
    let mut double = f.candidate.clone();
    double.generation = 400;
    double.definition.double_sided = true;
    preview
        .set_material_overlay(lease, Some(f.overlay(&double).unwrap()))
        .unwrap();
    let (_, double_inside) = render(&mut preview, images, &draft_input);
    let ds_changed = changed(&single_inside, &double_inside);
    assert!(
        ds_changed > 500,
        "inside sphere double-sided pixels: {ds_changed}"
    );
    preview.orbit = outside;
    preview.set_material_overlay(lease, Some(accepted)).unwrap();
    let (_, cancel_pixels) = render(&mut preview, images, &author_input);
    assert_eq!(
        cancel_pixels, author_pixels,
        "Cancel restores accepted Author, not Saved"
    );
    assert!(Arc::ptr_eq(
        &geometry,
        preview.studio.geometry.as_ref().unwrap()
    ));
    // Scalar IOR is in the current supported Raster domain. Retain it as a
    // positive case; the old IOR=1.7 rejection predates that implementation.
    let mut supported_ior = f.candidate.clone();
    supported_ior.generation += 1000;
    supported_ior.definition.extensions.ior = 1.7;
    preview
        .set_material_overlay(lease, Some(f.overlay(&supported_ior).unwrap()))
        .unwrap();
    let (_, ior_pixels) = render(&mut preview, images, &draft_input);
    assert_eq!(supported_ior.definition.extensions.ior, 1.7);
    let mut unsupported = supported_ior.clone();
    unsupported.generation += 1;
    // The present SSS scalar profile rejects this textured material.
    unsupported.definition.extensions.subsurface.weight = 0.5;
    preview
        .set_material_overlay(lease, Some(f.overlay(&unsupported).unwrap()))
        .unwrap();
    let mut encoder = context.device().create_command_encoder(&Default::default());
    let mut pins = context.device_resources().new_frame().unwrap();
    let mut frame = UiGpuFrame {
        resources: &mut Default::default(),
        context: &context,
        encoder: &mut encoder,
        pins: &mut pins,
        images,
        logical_size: Vec2::splat(192.),
        physical_size: (192, 192),
        scale_factor: 1.,
    };
    let failure = preview
        .encode_source(
            &mut frame,
            image_id,
            Rect::from_min_max(Vec2::ZERO, Vec2::splat(192.)),
            &draft_input,
            lease,
        )
        .unwrap_err();
    assert!(failure.contains("subsurface"), "{failure}");
    assert!(frame.images.get(image_id).is_none());
    assert_eq!(unsupported.definition.extensions.ior, 1.7);
    assert!(pollster::block_on(scope.pop()).is_none());
    let Ok(output) = std::env::var("CELL_MATERIAL_DRAFT_OUTPUT") else {
        return;
    };
    let path = std::path::Path::new(&output);
    std::fs::create_dir_all(path).unwrap();
    for (name, pixels) in [
        ("author", author_pixels),
        ("texture-draft", draft_pixels),
        ("scalar-100", scalar_pixels),
        ("blend", blend_pixels),
        ("mask", mask_pixels),
        ("uv", uv_pixels),
        ("inside-single", single_inside),
        ("inside-double", double_inside),
        ("cancel-author", cancel_pixels),
        ("supported-ior", ior_pixels),
    ] {
        std::fs::write(path.join(format!("{name}.rgba8")), &pixels).unwrap();
        image::save_buffer(
            path.join(format!("{name}.png")),
            &pixels,
            192,
            192,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    std::fs::write(path.join("profile.txt"),format!("Metal 192x192 Raster MaterialPreview; sphere + neutral floor; fixed exposure. True Core factory Texture proof, original blue vs new 2x2 pattern.\nChanged >8/channel: new texture {texture_changed}, UV {uv_changed}, inside DS {ds_changed}.\n100 scalar candidates use material-only; full draw/model/geometry/texture fingerprint counters unchanged. Source first commit is full; new source Cancel is explicitly cold full.\nBefore: {stats_before:?}\nAfter100: {stats_scalar:?}\nAfterUVResolve: {stats_uv:?}\nIOR 1.7 renders in its current supported domain; textured subsurface remains explicit Unsupported; f64 preserved. Cancel Author byte exact; validation scope None. No GUI/Project save acceptance claim.\n")).unwrap();
}

#[test]
#[ignore = "requires isolated actual Metal; optional CELL_CUTOUT_OUTPUT artifacts"]
fn gpu_original_cutout_mask_retains_visible_opaque_texels() {
    macro_rules! assert_pixels_eq {
        ($a:expr, $b:expr, $($message:tt)+) => {{
            let a = &$a; let b = &$b;
            let different = a.iter().zip(b.iter()).filter(|(a,b)| a != b).count();
            assert!(a == b, "{}; mismatched bytes={different}", format_args!($($message)+));
        }};
    }
    let context = pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .expect("material studio GPU adapter");
        eprintln!("author closure Metal GPU: {:?}", adapter.get_info());
        assert_eq!(adapter.get_info().backend, wgpu::Backend::Metal);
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
    // Preserve the committed RT3j input and current author UV offset. Read actual
    // embedded PNG bytes; do not substitute an all-opaque texture or lower cutoff.
    let glb = include_bytes!(
        "../../../../docs/development/evidence/pathtrace-rt3j-2026-10-06/cutout.glb"
    );
    let json_len = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
    let document: serde_json::Value = serde_json::from_slice(&glb[20..20 + json_len]).unwrap();
    let binary = &glb[28 + json_len..];
    let view_index = document["images"][0]["bufferView"].as_u64().unwrap() as usize;
    let view = &document["bufferViews"][view_index];
    let offset = view["byteOffset"].as_u64().unwrap_or(0) as usize;
    let len = view["byteLength"].as_u64().unwrap() as usize;
    let image = image::load_from_memory(&binary[offset..offset + len])
        .unwrap()
        .into_rgba8();
    assert_eq!(image.dimensions(), (2, 2));
    let pixels: Arc<[u8]> = image.into_raw().into();
    assert_eq!(
        pixels.as_ref(),
        &[
            255, 255, 255, 0, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 0
        ]
    );
    let (saved, _, lease) = crate::material_overlay::tests::fixture();
    let mut snapshot = saved.as_ref().clone();
    let texture_version = *snapshot.textures.keys().next().unwrap();
    let blob = db::BlobId::for_bytes(&pixels);
    let mut texture = snapshot.textures[&texture_version].as_ref().clone();
    texture.blocks[0].blob = blob;
    texture.blocks[0].len = 16;
    texture.mips[0].width = 2;
    texture.mips[0].height = 2;
    texture.mips[0].chunks[0].len = 16;
    snapshot.textures.insert(texture_version, Arc::new(texture));
    snapshot.blocks = std::collections::BTreeMap::from([(blob, pixels)]);
    let mut material = snapshot.materials[&snapshot.root].as_ref().clone();
    let value = &document["materials"][0];
    let pbr = &value["pbrMetallicRoughness"];
    material.model = MaterialModel::Pbr {
        base_color: serde_json::from_value(pbr["baseColorFactor"].clone()).unwrap(),
        metallic: pbr["metallicFactor"].as_f64().unwrap(),
        roughness: pbr["roughnessFactor"].as_f64().unwrap(),
        emissive: serde_json::from_value(value["emissiveFactor"].clone()).unwrap(),
        normal_scale: 1.,
        occlusion_strength: 1.,
        extensions: PbrExtensions::NEUTRAL,
    };
    assert_eq!(value["alphaMode"], "MASK");
    material.alpha = AlphaMode::Mask {
        cutoff: value["alphaCutoff"].as_f64().unwrap(),
    };
    assert_eq!(material.alpha, AlphaMode::Mask { cutoff: 0.6 });
    material.double_sided = false;
    material.textures[0].transform.offset = [0.125, 0.];
    material.textures[0].sampler = Sampler {
        wrap_u: WrapMode::Repeat,
        wrap_v: WrapMode::Repeat,
        min: FilterMode::Nearest,
        mag: FilterMode::Nearest,
        mip: Some(FilterMode::Nearest),
    };
    snapshot.materials.insert(snapshot.root, Arc::new(material));
    snapshot.prepared = pollster::block_on(scene_editor::PreparedResources::prepare(
        Some(Arc::new(
            editor_resources::resource_cache::ResourceCache::default(),
        )),
        &std::collections::BTreeMap::new(),
        &snapshot.textures,
        &std::collections::BTreeSet::from([texture_version]),
        &snapshot.blocks,
        &cell_storage::OperationContext::default(),
    ))
    .unwrap();
    let saved_input = MaterialPreviewInput {
        source: MaterialPreviewSource::Saved(Arc::new(snapshot)),
        model: None,
    };
    let mut hdr_names = vec![
        "cutout-sphere".to_owned(),
        "all-masked-floor".into(),
        "zero-blend-floor".into(),
        "all-masked-empty".into(),
        "standalone-mask".into(),
    ];
    for first in [false, true] {
        for stage in [
            "background-only",
            "mask-background",
            "blend-background",
            "all-masked-background",
            "front-only",
            "front-mask",
            "coplanar-only",
            "coplanar-mask",
            "later-blend-only",
            "mask-later-blend",
        ] {
            hdr_names.push(format!("{stage}-order-{first}"));
        }
    }
    let render_sequence = std::cell::Cell::new(0usize);
    let render = |preview: &mut MaterialPreview,
                  images: &mut render::ui::external_image::ExternalImageRegistry,
                  input: &MaterialPreviewInput| {
        const EDGE: u32 = 192;
        crate::preview_resource_frame::settle(&context, images, |frame| {
            preview.encode_source(
                frame,
                image_id,
                Rect::from_min_max(Vec2::ZERO, Vec2::splat(EDGE as f32)),
                input,
                lease,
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
            .encode_source(
                &mut frame,
                image_id,
                Rect::from_min_max(Vec2::ZERO, Vec2::splat(EDGE as f32)),
                input,
                lease,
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
        // Read the unchanged material pass before exposure/display in the same submission.
        let hdr = preview.gpu.as_ref().unwrap().view.linear_color().unwrap();
        let hdr_buffer = context.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("cutout-linear-hdr-readback"),
            size: u64::from(EDGE * EDGE * 8),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: hdr,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &hdr_buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(EDGE * 8),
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
        let (hdr_sender, hdr_receiver) = std::sync::mpsc::channel();
        hdr_buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                hdr_sender.send(result).unwrap();
            });
        context
            .device()
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(15)),
            })
            .unwrap();
        hdr_receiver
            .recv_timeout(std::time::Duration::from_secs(15))
            .unwrap()
            .unwrap();
        let hdr_pixels = hdr_buffer.slice(..).get_mapped_range().unwrap().to_vec();
        hdr_buffer.unmap();
        let index = render_sequence.get();
        render_sequence.set(index + 1);
        let name = hdr_names
            .get(index)
            .expect("each control render has a unique evidence name");
        if let Ok(output) = std::env::var("CELL_CUTOUT_OUTPUT") {
            let output = std::path::PathBuf::from(output);
            std::fs::create_dir_all(&output).unwrap();
            std::fs::write(output.join(format!("{name}.rgba16f")), hdr_pixels).unwrap();
        }
        assert!(pixels.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
        (target, pixels)
    };
    let (_, pixels) = render(&mut preview, images, &saved_input);
    let visible = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[1] > p[0].saturating_add(30) && p[1] > p[2].saturating_add(20))
        .count();
    assert!(
        visible > 100,
        "original .6 cutout must retain visible green opaque texels: {visible}"
    );
    let mut images_to_save = vec![("cutout-sphere".to_owned(), pixels)];
    fn variant(
        input: &MaterialPreviewInput,
        alpha: AlphaMode,
        base_alpha: f64,
    ) -> MaterialPreviewInput {
        let MaterialPreviewSource::Saved(saved) = &input.source else {
            panic!()
        };
        let mut snapshot = saved.as_ref().clone();
        let old = snapshot.root;
        let mut material = snapshot.materials[&old].as_ref().clone();
        material.alpha = alpha;
        let MaterialModel::Pbr { base_color, .. } = &mut material.model else {
            panic!()
        };
        base_color[3] = base_alpha;
        let root = ResourceVersion {
            asset: old.asset,
            revision: SystemIdGenerator.generate(),
        };
        snapshot.materials.remove(&old);
        snapshot.materials.insert(root, Arc::new(material));
        snapshot.root = root;
        snapshot.current_versions.insert(root.asset, root);
        MaterialPreviewInput {
            source: MaterialPreviewSource::Saved(Arc::new(snapshot)),
            model: None,
        }
    }
    let all_masked = variant(&saved_input, AlphaMode::Mask { cutoff: 0.6 }, 0.);
    let binary_blend = variant(&saved_input, AlphaMode::Blend, 1.);
    let zero_blend = variant(&saved_input, AlphaMode::Blend, 0.);
    let (_, masked_floor) = render(&mut MaterialPreview::default(), images, &all_masked);
    let (_, zero_floor) = render(&mut MaterialPreview::default(), images, &zero_blend);
    assert_eq!(
        masked_floor, zero_floor,
        "fully rejected Mask preserves the existing floor just like zero-alpha non-depth-writing Blend"
    );
    let mut empty_preview = MaterialPreview::default();
    empty_preview.set_ground(false);
    let (_, empty) = render(&mut empty_preview, images, &all_masked);
    assert!(
        empty.as_chunks::<4>().0.iter().all(|p| p == &empty[..4]),
        "fully rejected Mask leaves the uniform empty background"
    );
    images_to_save.push(("all-masked-floor".into(), masked_floor));
    images_to_save.push(("all-masked-empty".into(), empty));

    // Controlled disposable studio projection: same validated sphere geometry for
    // foreground and colored occluder. Only test scene transforms/material ordering
    // change; the original cutout texture, .6 threshold and .125 UV stay unchanged.
    fn layered(
        input: &MaterialPreviewInput,
        occluder_first: bool,
        location: i32,
        subject: bool,
    ) -> MaterialPreview {
        let mut preview = MaterialPreview::default();
        preview.set_ground(false);
        drop(
            preview
                .studio
                .prepare_source(&input.source, None, PreviewShape::Sphere, false, None, None)
                .unwrap(),
        );
        let geometry = Arc::get_mut(preview.studio.geometry.as_mut().unwrap()).unwrap();
        let foreground = geometry.projection.draws[0].clone();
        geometry.neutral.version.asset = if occluder_first {
            "asset:00000000-0000-7000-8000-000000000001"
        } else {
            "asset:ffffffff-ffff-7fff-bfff-ffffffffffff"
        }
        .parse()
        .unwrap();
        assert_eq!(
            geometry.neutral.version.asset < geometry.subject_material.asset,
            occluder_first
        );
        geometry.neutral.document = MaterialAsset {
            model: MaterialModel::Unlit {
                color: [1., 0., 0., 1.],
            },
            alpha: AlphaMode::Opaque,
            double_sided: false,
            textures: vec![],
        };
        let mut occluder = foreground.clone();
        occluder.material = Some(AssetRef {
            asset: geometry.neutral.version.asset,
            revision: Some(geometry.neutral.version.revision),
        });
        let (scale, along_camera) = match location {
            -1 => (2., -2.5),
            0 => (1., 0.),
            1 => (1.5, 1.),
            _ => unreachable!(),
        };
        let back = [
            std::f64::consts::FRAC_PI_4.sin() * 0.4_f64.cos(),
            0.4_f64.sin(),
            std::f64::consts::FRAC_PI_4.cos() * 0.4_f64.cos(),
        ];
        occluder.world = math::core::Affine3d::from_scale_rotation_translation(
            [scale; 3],
            [0., 0., 0., 1.],
            back.map(|v| v * along_camera),
        );
        geometry.projection.draws.clear();
        if subject {
            geometry.projection.draws.push(foreground);
        }
        geometry.projection.draws.push(occluder);
        preview
    }
    let green = |pixels: &[u8]| {
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[1] > p[0].saturating_add(30) && p[1] > p[2].saturating_add(20))
            .count()
    };
    let mut standalone = MaterialPreview::default();
    standalone.set_ground(false);
    let (_, standalone_mask) = render(&mut standalone, images, &saved_input);
    let red = |pixels: &[u8]| {
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] > p[1].saturating_add(30) && p[0] > p[2].saturating_add(30))
            .count()
    };
    for first in [false, true] {
        eprintln!("cutout depth gates opaque batch order first={first}");
        let (_, background) = render(
            &mut layered(&zero_blend, first, -1, true),
            images,
            &zero_blend,
        );
        assert!(
            red(&background) > 100,
            "background reference must contain its opaque colored draw"
        );
        let (_, mask_over_background) = render(
            &mut layered(&saved_input, first, -1, true),
            images,
            &saved_input,
        );
        let (_, blend_over_background) = render(
            &mut layered(&binary_blend, first, -1, true),
            images,
            &binary_blend,
        );
        assert!(green(&mask_over_background) > 100);
        assert_pixels_eq!(
            mask_over_background,
            blend_over_background,
            "binary Mask preserves the same holes and opaque colors as binary Blend against an actual opaque background, order={first}"
        );
        let (_, all_masked_background) = render(
            &mut layered(&all_masked, first, -1, true),
            images,
            &all_masked,
        );
        assert_pixels_eq!(
            all_masked_background,
            background,
            "rejected pixels cannot block a real farther draw in either opaque batch order={first}"
        );
        let (_, front_only) = render(
            &mut layered(&zero_blend, first, 1, true),
            images,
            &zero_blend,
        );
        assert!(
            red(&front_only) > 100,
            "front reference must contain its opaque colored draw"
        );
        let (_, front_over_mask) = render(
            &mut layered(&saved_input, first, 1, true),
            images,
            &saved_input,
        );
        assert_pixels_eq!(
            front_over_mask,
            front_only,
            "nearer opaque depth remains authoritative, order={first}"
        );
        let (_, coplanar_only) = render(
            &mut layered(&zero_blend, first, 0, true),
            images,
            &zero_blend,
        );
        let (_, coplanar_mask) = render(
            &mut layered(&saved_input, first, 0, true),
            images,
            &saved_input,
        );
        if first {
            assert!(
                green(&coplanar_mask) > 100,
                "LessEqual admits covered Mask after a coplanar opaque draw"
            );
        } else {
            assert_pixels_eq!(
                coplanar_mask,
                coplanar_only,
                "later coplanar opaque draw retains existing LessEqual overwrite order"
            );
        }
        // A later Blend draw behind the Mask must be visible through holes,
        // while retained Mask depth rejects it at every covered foreground pixel.
        let tint_blend = |preview: &mut MaterialPreview| {
            let geometry = Arc::get_mut(preview.studio.geometry.as_mut().unwrap()).unwrap();
            geometry.neutral.document.alpha = AlphaMode::Blend;
            geometry.neutral.document.model = MaterialModel::Unlit {
                color: [1., 0., 0., 0.5],
            };
        };
        let mut blend_reference = layered(&zero_blend, first, -1, true);
        tint_blend(&mut blend_reference);
        let (_, later_blend_only) = render(&mut blend_reference, images, &zero_blend);
        assert!(
            red(&later_blend_only) > 100,
            "later Blend reference must be nonempty"
        );
        let mut blend_behind = layered(&saved_input, first, -1, true);
        tint_blend(&mut blend_behind);
        let (_, mask_then_blend) = render(&mut blend_behind, images, &saved_input);
        let background = &standalone_mask[..4];
        let expected: Vec<u8> = standalone_mask
            .as_chunks::<4>()
            .0
            .iter()
            .zip(later_blend_only.as_chunks::<4>().0.iter())
            .flat_map(|(foreground, behind)| {
                if foreground == background {
                    behind.iter().copied()
                } else {
                    foreground.iter().copied()
                }
            })
            .collect();
        assert_pixels_eq!(
            mask_then_blend,
            expected,
            "later Blend depth-tests through holes and behind covered Mask, order={first}"
        );
        images_to_save.push((format!("later-blend-order-{first}"), mask_then_blend));
        images_to_save.push((
            format!("mask-background-order-{first}"),
            mask_over_background,
        ));
        images_to_save.push((
            format!("masked-background-order-{first}"),
            all_masked_background,
        ));
        images_to_save.push((format!("front-order-{first}"), front_over_mask));
        images_to_save.push((format!("coplanar-order-{first}"), coplanar_mask));
    }
    assert_eq!(render_sequence.get(), hdr_names.len());
    assert!(pollster::block_on(scope.pop()).is_none());
    if let Ok(output) = std::env::var("CELL_CUTOUT_OUTPUT") {
        let path = std::path::PathBuf::from(output);
        std::fs::create_dir_all(&path).unwrap();
        for (name, pixels) in images_to_save {
            image::save_buffer(
                path.join(format!("{name}.png")),
                &pixels,
                192,
                192,
                image::ColorType::Rgba8,
            )
            .unwrap();
            std::fs::write(path.join(format!("{name}.rgba8")), &pixels).unwrap();
        }
        std::fs::write(path.join("counts.txt"), format!("original cutoff=.6 UV=.125 green subject pixels={visible}\nall-masked floor/empty and both opaque-order background/front/coplanar comparisons passed; validation None\n")).unwrap();
    }
}
