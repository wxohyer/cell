use super::*;
use crate::material_overlay::{MaterialPreviewSourceKind, QualifiedMaterialAuthor};

#[test]
#[ignore = "requires isolated actual Metal execution and CELL_MATERIAL_AUTHOR_OUTPUT"]
fn gpu_author_closure_texture_draft_cancel_and_invalid_owner_lease_clear_image() {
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
    let (saved, proof, lease) = crate::material_overlay::author_tests::fixture(true);
    let saved_input = MaterialPreviewInput {
        source: MaterialPreviewSource::Saved(saved),
        model: None,
    };
    let author_input = MaterialPreviewInput {
        source: MaterialPreviewSource::Author(proof.clone()),
        model: None,
    };
    let parameters_input = MaterialPreviewInput {
        source: MaterialPreviewSource::AuthorParameters(proof.anchor()),
        model: None,
    };
    let qualification = QualifiedMaterialAuthor::from_author_snapshot(&proof, lease).unwrap();
    let author = crate::material_overlay::author_tests::candidate(&proof);
    let accepted = qualification.overlay_author(&author, proof.key()).unwrap();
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
    let (_, saved_pixels) = render(&mut preview, images, &saved_input);
    let geometry = preview.studio.geometry.as_ref().unwrap().clone();
    preview.set_material_overlay(lease, None).unwrap();
    let (_, parameters_pixels) = render(&mut preview, images, &parameters_input);
    assert!(Arc::ptr_eq(
        &geometry,
        preview.studio.geometry.as_ref().unwrap()
    ));
    assert!(
        preview
            .studio
            .material_slot
            .as_ref()
            .unwrap()
            .textures
            .is_empty()
    );
    preview
        .set_material_overlay(lease, Some(accepted.clone()))
        .unwrap();
    let (_, author_pixels) = render(&mut preview, images, &author_input);
    assert!(Arc::ptr_eq(
        &geometry,
        preview.studio.geometry.as_ref().unwrap()
    ));
    let changed = |a: &[u8], b: &[u8]| {
        a.as_chunks::<4>()
            .0
            .iter()
            .zip(b.as_chunks::<4>().0.iter())
            .filter(|(a, b)| (0..3).any(|i| a[i].abs_diff(b[i]) > 8))
            .count()
    };
    let texture_changes = changed(&saved_pixels, &author_pixels);
    assert!(
        changed(&parameters_pixels, &author_pixels) > 500,
        "completion replaces the actual parameter-only sphere pixels with author textures"
    );
    assert_eq!(
        preview.studio.material_slot.as_ref().unwrap().textures,
        proof.material().textures
    );
    assert!(
        texture_changes > 500,
        "new author texture must change actual pixels: {texture_changes}"
    );
    let mut draft = author.clone();
    draft.kind = MaterialPreviewSourceKind::Draft;
    draft.generation += 1;
    draft.parameters.base_color = [0.05, 0.9, 0.05, 1.];
    preview
        .set_material_overlay(
            lease,
            Some(qualification.overlay_author(&draft, proof.key()).unwrap()),
        )
        .unwrap();
    let (_, draft_pixels) = render(&mut preview, images, &author_input);
    assert!(changed(&author_pixels, &draft_pixels) > 500);
    preview.set_material_overlay(lease, Some(accepted)).unwrap();
    let (_, cancel_pixels) = render(&mut preview, images, &author_input);
    assert_eq!(
        author_pixels, cancel_pixels,
        "Cancel must recover the accepted AUTHOR, not Saved"
    );
    assert!(Arc::ptr_eq(
        &geometry,
        preview.studio.geometry.as_ref().unwrap()
    ));
    for bad_owner in [true, false] {
        if images.get(image_id).is_none() {
            let _ = render(&mut preview, images, &author_input);
        }
        assert!(images.get(image_id).is_some());
        let input = if bad_owner {
            MaterialPreviewInput {
                source: MaterialPreviewSource::Author(Arc::new(proof.as_ref().clone())),
                model: None,
            }
        } else {
            author_input.clone()
        };
        let supplied = if bad_owner {
            lease
        } else {
            MaterialPreviewLease {
                view_generation: lease.view_generation + 1,
                ..lease
            }
        };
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
        assert!(
            preview
                .encode_source(
                    &mut frame,
                    image_id,
                    Rect::from_min_max(Vec2::ZERO, Vec2::splat(192.)),
                    &input,
                    supplied
                )
                .is_err()
        );
        assert!(frame.images.get(image_id).is_none());
    }
    assert_eq!(
        proof.material().model.base_parameters().unwrap(),
        author.parameters
    );
    assert!(pollster::block_on(scope.pop()).is_none());
    let output =
        std::env::var("CELL_MATERIAL_AUTHOR_OUTPUT").expect("task artifact directory required");
    std::fs::create_dir_all(&output).unwrap();
    for (name, pixels) in [
        ("saved", saved_pixels),
        ("author-parameters", parameters_pixels),
        ("author-texture", author_pixels),
        ("scalar-draft", draft_pixels),
        ("cancel-author", cancel_pixels),
    ] {
        let path = std::path::Path::new(&output);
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
    std::fs::write(std::path::Path::new(&output).join("profile.txt"),format!(
        "Native Metal, 192x192, raster MaterialPreview, exposure 1, sphere + independent neutral floor.\nSources: formal sealed factory backed by real Memory ProjectResourceSession.\nCapture: display-transformed RGBA8 sRGB, not HDR radiance.\nSaved/Author changed pixels (>8 per channel): {texture_changes}.\nScalar Cancel is byte-identical to Author; whole-owner and Host-lease rejection unregister the image.\nNo GUI/session lifetime acceptance claim.\n"
    )).unwrap();
}
