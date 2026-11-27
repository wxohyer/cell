//! Feature-off sealed HDR -> existing Raster preparation. Not App/Recipe loading.
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
use cell_3d::asset::*;
use db::BlobId;
use render::three_d::{EnvironmentPrepareLimits, PreparedEnvironment, environment_texture::*};
use std::{cell::Cell, mem::size_of};

fn proof(pixels: &[[u16; 4]], width: u32, height: u32, format: PixelFormat) -> VerifiedTextureMips {
    let bytes: Vec<u8> = match format {
        PixelFormat::Rgba16Float => pixels
            .iter()
            .flatten()
            .flat_map(|v| v.to_le_bytes())
            .collect(),
        PixelFormat::Rgba8Unorm => vec![127; pixels.len() * 4],
    };
    TextureAsset {
        encoding: cell_3d::asset::TextureEncoding::Raw,
        format,
        origin: PixelOrigin::TopLeft,
        blocks: vec![DataBlock {
            role: "pixels".into(),
            blob: BlobId::for_bytes(&bytes),
            len: bytes.len() as u64,
        }],
        mips: vec![TextureMip {
            width,
            height,
            chunks: vec![BlobSpan {
                role: "pixels".into(),
                offset: 0,
                len: bytes.len() as u64,
            }],
        }],
    }
    .decode_verified_mips(bytes.len() as u64, |_| Some(bytes.as_slice()))
    .unwrap()
}
fn image(proof: &VerifiedTextureMips) -> Result<RadianceImage, EnvironmentTextureError> {
    let estimate = estimate_radiance_image(proof, Default::default(), Default::default())?;
    radiance_image_from_texture(
        proof,
        Default::default(),
        Default::default(),
        estimate.managed_peak_bytes,
        &|| false,
    )
}
fn reference() -> (VerifiedTextureMips, Vec<[f32; 3]>) {
    (
        proof(
            &[
                [0x4000, 0x3c00, 0x3800, 0],
                [0x4400, 0x3800, 0x3c00, 0xbc00],
                [0x3c00, 0x4200, 0x4000, 0x4000],
                [0x3800, 0x4000, 0x4600, 0x3c00],
            ],
            2,
            2,
            PixelFormat::Rgba16Float,
        ),
        vec![[2., 1., 0.5], [4., 0.5, 1.], [1., 3., 2.], [0.5, 2., 6.]],
    )
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn feature_off_linear_radiance_keeps_bits_and_source_alpha_is_not_light_energy() {
    let p = proof(
        &[[0x8000, 1, 0x4000, 0xbc00], [0x7b53, 0x3c00, 0, 0x7bff]],
        2,
        1,
        PixelFormat::Rgba16Float,
    );
    let before = p[0].bytes().to_vec();
    let result = image(&p).unwrap();
    assert_eq!((result.width, result.height), (2, 1));
    assert_eq!(
        result.pixels[0].map(f32::to_bits),
        [(-0f32).to_bits(), 2f32.powi(-24).to_bits(), 2f32.to_bits()]
    );
    assert_eq!(result.pixels[1], [60000., 1., 0.]);
    assert_eq!(p[0].bytes(), before);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn raster_role_rejects_rgba8_negative_and_above_existing_60000_without_clamp() {
    assert!(matches!(
        image(&proof(&[[0; 4]], 1, 1, PixelFormat::Rgba8Unorm)),
        Err(EnvironmentTextureError::Unsupported(_))
    ));
    for bits in [0x8001, 0xbc00, 0xfbff] {
        assert!(matches!(
            image(&proof(
                &[[bits, 0, 0, 0x3c00]],
                1,
                1,
                PixelFormat::Rgba16Float
            )),
            Err(EnvironmentTextureError::Invalid(_))
        ));
    }
    let p = proof(
        &[[0x7b54, 0x7bff, 0, 0x3c00]],
        1,
        1,
        PixelFormat::Rgba16Float,
    );
    let before = p[0].bytes().to_vec();
    assert!(matches!(
        image(&p),
        Err(EnvironmentTextureError::Unsupported(_))
    ));
    assert_eq!(p[0].bytes(), before);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn caller_can_only_tighten_raster_limits_and_cannot_borrow_trace_allowance() {
    let (p, _) = reference();
    let default =
        estimate_raster_environment_texture(&p, Default::default(), Default::default()).unwrap();
    let raised = EnvironmentPrepareLimits {
        max_dimension: u32::MAX,
        max_pixels: u64::MAX,
        max_source_bytes: u64::MAX,
        max_packed_bytes: u64::MAX,
    };
    assert_eq!(
        estimate_raster_environment_texture(&p, raised, Default::default()).unwrap(),
        default
    );
    for limits in [
        EnvironmentPrepareLimits {
            max_dimension: 1,
            ..Default::default()
        },
        EnvironmentPrepareLimits {
            max_pixels: 3,
            ..Default::default()
        },
        EnvironmentPrepareLimits {
            max_source_bytes: 47,
            ..Default::default()
        },
        EnvironmentPrepareLimits {
            max_packed_bytes: 0,
            ..Default::default()
        },
    ] {
        let calls = Cell::new(0);
        assert!(matches!(
            prepare_environment_from_texture(&p, limits, Default::default(), u64::MAX, &|| {
                calls.set(calls.get() + 1);
                false
            }),
            Err(EnvironmentTextureError::Budget(_))
        ));
        assert_eq!(calls.get(), 0);
    }
    let residency = EnvironmentTextureResidency {
        additional_host_bytes: EnvironmentPrepareLimits::default().max_source_bytes,
    };
    assert!(estimate_raster_environment_texture(&p, raised, residency).is_err());
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn phase_peak_counts_single_rgb_vector_and_fixed_prefilter_coexistence_once() {
    let (p, _) = reference();
    let residency = EnvironmentTextureResidency {
        additional_host_bytes: 1234,
    };
    let estimate = estimate_raster_environment_texture(&p, Default::default(), residency).unwrap();
    assert_eq!(
        estimate.radiance.output_retained_bytes,
        4 * 12 + size_of::<RadianceImage>() as u64
    );
    assert_eq!(estimate.radiance.proof_retained_bytes, p.retained_bytes());
    assert_eq!(
        estimate.preparation_peak_bytes,
        PreparedEnvironment::managed_peak_bytes() as u64
    );
    assert_eq!(
        estimate.managed_peak_bytes,
        p.retained_bytes()
            + 1234
            + 4 * 12
            + size_of::<RadianceImage>() as u64
            + estimate.preparation_peak_bytes
    );
    let calls = Cell::new(0);
    assert!(
        prepare_environment_from_texture(
            &p,
            Default::default(),
            residency,
            estimate.managed_peak_bytes - 1,
            &|| {
                calls.set(calls.get() + 1);
                false
            }
        )
        .is_err()
    );
    assert_eq!(calls.get(), 0);
    assert!(
        estimate_raster_environment_texture(
            &p,
            Default::default(),
            EnvironmentTextureResidency {
                additional_host_bytes: u64::MAX
            }
        )
        .is_err()
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn cancellation_in_validation_fill_and_prefilter_returns_no_candidate() {
    let p = proof(&vec![[0x3c00; 4]; 2048], 2048, 1, PixelFormat::Rgba16Float);
    let estimate =
        estimate_raster_environment_texture(&p, Default::default(), Default::default()).unwrap();
    for stop in [1, 3, 5, 6, 7, 8, 10] {
        let calls = Cell::new(0);
        let result = prepare_environment_from_texture(
            &p,
            Default::default(),
            Default::default(),
            estimate.managed_peak_bytes,
            &|| {
                let n = calls.get() + 1;
                calls.set(n);
                n >= stop
            },
        );
        assert!(result.unwrap_err().to_string().contains("cancelled"));
        assert_eq!(calls.get(), stop);
    }
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn sealed_texture_uses_existing_prefilter_exact_source_digest_and_packed_profile() {
    let (p, rgb) = reference();
    let estimate =
        estimate_raster_environment_texture(&p, Default::default(), Default::default()).unwrap();
    let a = prepare_environment_from_texture(
        &p,
        Default::default(),
        Default::default(),
        estimate.managed_peak_bytes,
        &|| false,
    )
    .unwrap();
    let b = PreparedEnvironment::prepare(2, 2, &rgb, Default::default(), &|| false).unwrap();
    assert_eq!(a.digest(), b.digest());
    assert_eq!(a.source_bytes(), 48);
    assert_eq!(a.packed_bytes(), b.packed_bytes());
    assert_eq!(a.retained_layout_bytes(), b.retained_layout_bytes());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "real Metal pipeline pairing; run explicitly and serially"]
fn texture_and_original_rgb_render_identical_sky_and_reuse_for_view_factors() {
    use cell_graphics::paint_image::ExternalImageId;
    use render::{
        RenderContext, UiMeshRenderer, core::frame_resources::FrameResourceBudget, three_d::*,
        ui::external_image::ExternalImageTarget,
    };
    use std::sync::Arc;
    let ctx = pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance.request_adapter(&Default::default()).await.unwrap();
        eprintln!("HDR Raster bridge adapter: {:?}", adapter.get_info());
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .unwrap();
        RenderContext::new(instance, device, queue, None, None)
    });
    let error_scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let renderer = StaticSceneRenderer::new(&ctx, Default::default());
    let mut view = StaticSceneView::new(&renderer, Default::default());
    view.set_shading(ShadingSettings {
        mode: ShadingMode::MaterialPreview,
        exposure: 1.,
        tone_mapping: true,
    });
    let target = UiMeshRenderer::new_with_format(&ctx, wgpu::TextureFormat::Rgba8UnormSrgb)
        .external_images_mut()
        .create_target(
            ExternalImageId::new(),
            32,
            32,
            wgpu::TextureFormat::Rgba8UnormSrgb,
        )
        .unwrap();
    let (p, rgb) = reference();
    let estimate =
        estimate_raster_environment_texture(&p, Default::default(), Default::default()).unwrap();
    let converted = prepare_environment_from_texture(
        &p,
        Default::default(),
        Default::default(),
        estimate.managed_peak_bytes,
        &|| false,
    )
    .unwrap();
    let original = PreparedEnvironment::prepare(2, 2, &rgb, Default::default(), &|| false).unwrap();
    assert_eq!(converted.digest(), original.digest());
    let settings = StudioEnvironment {
        intensity: 0.3,
        rotation_radians: 0.,
        background: true,
    };
    let capture = |view: &mut StaticSceneView, target: &ExternalImageTarget| {
        let mut encoder = ctx.device().create_command_encoder(&Default::default());
        renderer
            .encode(
                view,
                &mut encoder,
                target,
                StaticCamera {
                    view_projection: [
                        [1., 0., 0., 0.],
                        [0., 1., 0., 0.],
                        [0., 0., 1., 0.],
                        [0., 0., 0., 1.],
                    ],
                    origin: [0.; 3],
                    forward: [0., 0., -1.],
                },
                [0., 0., 0., 1.],
            )
            .unwrap();
        let buffer = ctx.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("HDR Raster bridge readback"),
            size: 256 * 32,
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
                    bytes_per_row: Some(256),
                    rows_per_image: Some(32),
                },
            },
            wgpu::Extent3d {
                width: 32,
                height: 32,
                depth_or_array_layers: 1,
            },
        );
        let mut pins = ctx.device_resources().new_frame().unwrap();
        renderer.pin_frame(&mut pins).unwrap();
        view.pin_frame(&mut pins).unwrap();
        target.pin_frame(&mut pins).unwrap();
        ctx.device_resources()
            .submit_tracked(encoder.finish(), pins)
            .unwrap();
        let (tx, rx) = flume::bounded(1);
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                tx.send(result).unwrap();
            });
        ctx.device()
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(10)),
            })
            .unwrap();
        rx.recv().unwrap().unwrap();
        let bytes = buffer
            .slice(..)
            .get_mapped_range()
            .unwrap()
            .as_chunks::<256>()
            .0
            .iter()
            .flat_map(|row| row[..128].iter().copied())
            .collect::<Vec<_>>();
        buffer.unmap();
        bytes
    };
    renderer
        .set_environment_image(&mut view, Some((&original, settings)))
        .unwrap();
    let expected = capture(&mut view, &target);
    assert_eq!(expected.len(), 4096);
    assert!(
        expected
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[..3] != [0, 0, 0])
    );
    let uploads = renderer.shared_auxiliary_stats().studio_uploads;
    let mut budget = FrameResourceBudget::new(render::core::frame_resources::FrameResourceLimits {
        upload_bytes: 0,
        ..Default::default()
    });
    assert!(
        renderer
            .set_environment_image_with_budget(&mut view, Some((&converted, settings)), &mut budget)
            .unwrap()
    );
    assert_eq!(capture(&mut view, &target), expected);
    renderer
        .set_environment_image_with_budget(
            &mut view,
            Some((
                &converted,
                StudioEnvironment {
                    intensity: 0.7,
                    rotation_radians: 1.,
                    ..settings
                },
            )),
            &mut budget,
        )
        .unwrap();
    let changed = capture(&mut view, &target);
    assert_ne!(changed, expected);
    assert_eq!(view.environment_image_digest(), Some(converted.digest()));
    assert_eq!(renderer.shared_auxiliary_stats().studio_uploads, uploads);
    assert_eq!(budget.stats().dynamic_upload_reserved_bytes, 0);
    assert!(pollster::block_on(error_scope.pop()).is_none());
}
