use super::*;
use crate::material_overlay::QualifiedMaterialAuthor;
#[test]
#[ignore = "requires serial actual Metal and CELL_MATERIAL_DRAFT_OUTPUT"]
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
        a.chunks_exact(4)
            .zip(b.chunks_exact(4))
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
    let mut unsupported = f.candidate.clone();
    unsupported.definition.extensions.ior = 1.7;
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
    assert!(failure.contains("IOR/specular"), "{failure}");
    assert!(frame.images.get(image_id).is_none());
    assert_eq!(unsupported.definition.extensions.ior, 1.7);
    assert!(pollster::block_on(scope.pop()).is_none());
    let output = std::env::var("CELL_MATERIAL_DRAFT_OUTPUT").expect("task artifacts path");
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
    std::fs::write(path.join("profile.txt"),format!("Metal 192x192 Raster MaterialPreview; sphere + neutral floor; fixed exposure. True Core factory Texture proof, original blue vs new 2x2 pattern.\nChanged >8/channel: new texture {texture_changed}, UV {uv_changed}, inside DS {ds_changed}.\n100 scalar candidates use material-only; full draw/model/geometry/texture fingerprint counters unchanged. Source first commit is full; new source Cancel is explicitly cold full.\nBefore: {stats_before:?}\nAfter100: {stats_scalar:?}\nAfterUVResolve: {stats_uv:?}\nNonneutral IOR remains explicit Unsupported; f64 preserved. Cancel Author byte exact; validation scope None. No GUI/Project save acceptance claim.\n")).unwrap();
}
