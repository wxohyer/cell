use super::*;
use crate::core::frame_resources::FrameResourceLimits;
use eui::{FontAtlas, Renderer, SharedFontAtlas, UiTextureAtlas};
use math::{Color32, Rect};
use std::{cell::RefCell, rc::Rc, time::Duration};

const WIDTH: u32 = 128;
const HEIGHT: u32 = 64;
const LOGICAL_SIZE: Vec2 = Vec2::new(64.0, 32.0);

fn rect(min: Vec2, size: Vec2) -> Rect {
    Rect::from_min_max(min, min + size)
}

fn layer(font: &SharedFontAtlas, size: Vec2, red: u8) -> UiMesh {
    let mut font = font.borrow_mut();
    let mut paint = Renderer::new(&mut font, None);
    let clip = rect(Vec2::new(2.0, 0.5), size - Vec2::new(3.5, 2.0));
    paint.push_clip(clip);
    paint.draw_rounded_rect(
        rect(Vec2::new(0.25, 1.25), size - Vec2::new(1.5, 1.75)),
        3.5,
        Some(Color32::from_rgba_unmultiplied(red, 145, 211, 137)),
        None,
    );
    paint.draw_rect(
        rect(Vec2::new(4.5, 4.75), Vec2::new(14.5, 11.5)),
        Some(Color32::from_rgba_unmultiplied(210, 65, 89, 87)),
        None,
    );
    paint.draw_text(Vec2::new(4.0, 8.0), "UI", Color32::black(), 9.0, None);
    paint.pop_clip();
    paint.into_mesh()
}

fn window_mesh(
    font: &SharedFontAtlas,
    requests: &[UiSurfaceRequest<'_>],
    positions: &[Vec2],
    composite: bool,
) -> UiMesh {
    let mut font = font.borrow_mut();
    let mut paint = Renderer::new(&mut font, None);
    let viewport = rect(Vec2::ZERO, LOGICAL_SIZE);
    paint.draw_rect(viewport, Some(Color32::from_rgb(255, 250, 241)), None);
    for (request, position) in requests.iter().zip(positions) {
        let bounds = rect(*position, request.logical_size);
        if composite {
            paint.draw_external_image(request.id, bounds, Color32::white());
        } else {
            paint
                .draw_mesh_translated_clipped(request.mesh, bounds, *position)
                .unwrap();
        }
    }
    // A later translucent draw covers both tiles to check painter order.
    paint.draw_rect(
        rect(Vec2::new(20.0, 20.0), Vec2::new(32.0, 4.0)),
        Some(Color32::from_rgba_unmultiplied(12, 50, 90, 94)),
        None,
    );
    paint.into_mesh()
}

fn wait(ctx: &RenderContext<'_>) {
    ctx.device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(10)),
        })
        .unwrap();
}

fn read_pixels(
    ctx: &RenderContext<'_>,
    renderer: &UiMeshRenderer,
    mut encoder: wgpu::CommandEncoder,
    mut pins: FramePins,
) -> Vec<u8> {
    let size = wgpu::Extent3d {
        width: WIDTH,
        height: HEIGHT,
        depth_or_array_layers: 1,
    };
    let output = ctx.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("UI surface regression window"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: renderer.surface_format(),
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let buffer = ctx.device().create_buffer(&wgpu::BufferDescriptor {
        label: Some("UI surface regression readback"),
        size: u64::from(WIDTH * HEIGHT * 4),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    renderer.encode_to_view_with_grid(
        &mut encoder,
        &output.create_view(&Default::default()),
        wgpu::Color::BLACK,
        None,
    );
    encoder.copy_texture_to_buffer(
        output.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(WIDTH * 4),
                rows_per_image: Some(HEIGHT),
            },
        },
        size,
    );
    renderer.pin_frame(&mut pins).unwrap();
    ctx.device_resources()
        .submit_tracked(encoder.finish(), pins)
        .unwrap();
    let (send, receive) = std::sync::mpsc::channel();
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            send.send(result).unwrap();
        });
    wait(ctx);
    receive
        .recv_timeout(Duration::from_secs(10))
        .unwrap()
        .unwrap();
    let result = buffer.slice(..).get_mapped_range().unwrap().to_vec();
    buffer.unmap();
    result
}

#[test]
#[ignore = "requires a real GPU adapter for sRGB and Unorm pixel comparison"]
fn independent_surface_passes_match_direct_paint_and_abandon_safely() {
    pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance.request_adapter(&Default::default()).await.unwrap();
        eprintln!("UI surface GPU: {:?}", adapter.get_info());
        let (device, queue) = adapter.request_device(&Default::default()).await.unwrap();
        let ctx = RenderContext::new(instance, device, queue, None, None);
        let font = FontAtlas::default_shared();
        font.borrow_mut().set_scale_factor(2.0);
        let images = Rc::new(RefCell::new(UiTextureAtlas::new(1, 1)));
        let left_size = Vec2::new(23.0, 21.5);
        let right_size = Vec2::new(27.0, 25.0);
        let left_mesh = layer(&font, left_size, 20);
        let right_mesh = layer(&font, right_size, 180);
        let updated_mesh = layer(&font, left_size, 240);
        assert!(!left_mesh.glyphs.is_empty());
        let left = UiSurfaceRequest {
            id: ExternalImageId::new(),
            generation: 1,
            mesh: &left_mesh,
            dependencies: &[],
            logical_size: left_size,
            physical_size: [46, 43],
            target: UiSurfaceTargetSpec::WindowLayer,
        };
        let right = UiSurfaceRequest {
            id: ExternalImageId::new(),
            generation: 1,
            mesh: &right_mesh,
            dependencies: &[],
            logical_size: right_size,
            physical_size: [54, 50],
            target: UiSurfaceTargetSpec::WindowLayer,
        };
        let requests = [left, right];
        let positions = [Vec2::new(2.5, 3.5), Vec2::new(31.5, 1.5)];
        let direct = window_mesh(&font, &requests, &positions, false);
        let composite = window_mesh(&font, &requests, &positions, true);
        let root_dependencies = requests.map(|request| UiSurfaceDependency {
            image: request.id,
            generation: request.generation,
        });
        let root = UiSurfaceRequest {
            id: ExternalImageId::new(),
            generation: 1,
            mesh: &composite,
            dependencies: &root_dependencies,
            logical_size: LOGICAL_SIZE,
            physical_size: [WIDTH, HEIGHT],
            target: UiSurfaceTargetSpec::WindowLayer,
        };
        let root_composite = {
            let mut font = font.borrow_mut();
            let mut paint = Renderer::new(&mut font, None);
            paint.draw_external_image(root.id, rect(Vec2::ZERO, LOGICAL_SIZE), Color32::white());
            paint.into_mesh()
        };

        for format in [TextureFormat::Bgra8UnormSrgb, TextureFormat::Rgba8Unorm] {
            let validation = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
            let mut renderer = UiMeshRenderer::new_with_format(&ctx, format);
            assert!(renderer.update_viewport_translated(&ctx, LOGICAL_SIZE, Vec2::ZERO));
            renderer
                .prepare_frame(&ctx, &font, &images, Some(&direct))
                .unwrap();
            let mut cache = UiSurfaceCache::default();
            let encoder = || ctx.device().create_command_encoder(&Default::default());
            let pins = || ctx.device_resources().new_frame().unwrap();
            let expected = read_pixels(&ctx, &renderer, encoder(), pins());

            renderer
                .prepare_frame(&ctx, &font, &images, Some(&composite))
                .unwrap();
            let mut surface_encoder = encoder();
            let mut surface_pins = pins();
            let mut resources = FrameResourceBudget::default();
            for request in requests {
                assert_eq!(
                    cache
                        .prepare_surface(
                            &ctx,
                            &mut renderer,
                            &mut surface_encoder,
                            &mut surface_pins,
                            &mut resources,
                            request
                        )
                        .unwrap(),
                    UiSurfaceOutcome::Encoded
                );
                assert!(!cache.is_ready(&renderer, &request));
            }
            let actual = read_pixels(&ctx, &renderer, surface_encoder, surface_pins);
            cache.finish_frame(&mut renderer, true);
            let max_difference = actual
                .iter()
                .zip(expected)
                .map(|(a, b)| a.abs_diff(b))
                .max();
            assert!(max_difference <= Some(3), "{format:?}: {max_difference:?}");
            assert_eq!(cache.stats().submitted_passes, 2);
            assert_eq!(cache.stats().submitted_pixels, 46 * 43 + 54 * 50);

            let mut idle_encoder = encoder();
            let mut idle_pins = pins();
            let mut resources = FrameResourceBudget::default();
            for request in requests.into_iter().cycle().take(240) {
                assert_eq!(
                    cache
                        .prepare_surface(
                            &ctx,
                            &mut renderer,
                            &mut idle_encoder,
                            &mut idle_pins,
                            &mut resources,
                            request
                        )
                        .unwrap(),
                    UiSurfaceOutcome::Reused
                );
            }
            assert_eq!(cache.stats().encoded_passes, 2);
            assert_eq!(cache.stats().cache_hits, 240);
            assert_eq!(resources.stats().dynamic_upload_reserved_bytes, 0);

            let [left, right] = requests;
            let update = UiSurfaceRequest {
                generation: 2,
                mesh: &updated_mesh,
                ..left
            };
            assert_eq!(renderer.external_images().stats().images, 0);
            let old_left = renderer.surface_targets().get(left.id).unwrap().clone();
            let old_right = renderer.surface_targets().get(right.id).unwrap().clone();
            let mut constrained = FrameResourceBudget::new(FrameResourceLimits {
                upload_bytes: 0,
                ..Default::default()
            });
            assert!(matches!(
                cache.prepare_surface(
                    &ctx,
                    &mut renderer,
                    &mut idle_encoder,
                    &mut idle_pins,
                    &mut constrained,
                    update
                ),
                Err(UiSurfaceError::FrameBudget(
                    FrameResourceError::UploadBudgetExceeded
                ))
            ));
            assert!(cache.is_ready(&renderer, &left));
            assert_eq!(
                cache
                    .prepare_surface(
                        &ctx,
                        &mut renderer,
                        &mut idle_encoder,
                        &mut idle_pins,
                        &mut resources,
                        update
                    )
                    .unwrap(),
                UiSurfaceOutcome::Encoded
            );
            assert_eq!(
                cache
                    .prepare_surface(
                        &ctx,
                        &mut renderer,
                        &mut idle_encoder,
                        &mut idle_pins,
                        &mut resources,
                        right
                    )
                    .unwrap(),
                UiSurfaceOutcome::Reused
            );
            assert!(!Arc::ptr_eq(
                renderer.surface_targets().get(left.id).unwrap(),
                &old_left
            ));
            assert!(Arc::ptr_eq(
                renderer.surface_targets().get(right.id).unwrap(),
                &old_right
            ));
            drop((idle_encoder, idle_pins));
            cache.finish_frame(&mut renderer, false);
            assert!(cache.is_ready(&renderer, &left));
            assert!(!cache.is_ready(&renderer, &update));
            assert!(Arc::ptr_eq(
                renderer.surface_targets().get(left.id).unwrap(),
                &old_left
            ));
            assert_eq!(cache.stats().abandoned_passes, 1);

            let mut retry_encoder = encoder();
            let mut retry_pins = pins();
            assert_eq!(
                cache
                    .prepare_surface(
                        &ctx,
                        &mut renderer,
                        &mut retry_encoder,
                        &mut retry_pins,
                        &mut FrameResourceBudget::default(),
                        update
                    )
                    .unwrap(),
                UiSurfaceOutcome::Encoded
            );
            let updated = read_pixels(&ctx, &renderer, retry_encoder, retry_pins);
            cache.finish_frame(&mut renderer, true);
            assert!(cache.is_ready(&renderer, &update));
            assert!(cache.is_ready(&renderer, &right));
            assert_ne!(updated, actual);
            assert_eq!(cache.stats().submitted_passes, 3);
            cache.retain_surfaces(&mut renderer, |id| id == right.id);
            assert!(renderer.surface_targets().get(left.id).is_none());
            assert_eq!(renderer.external_images().stats().images, 0);

            // A fresh dependency graph must never encode its parent against a
            // missing child, a mismatched generation, or a recursive reference.
            renderer
                .prepare_frame(&ctx, &font, &images, Some(&root_composite))
                .unwrap();
            let mut nested_encoder = encoder();
            let mut nested_pins = pins();
            let mut resources = FrameResourceBudget::default();
            assert!(matches!(
                cache.prepare_surface(&ctx, &mut renderer, &mut nested_encoder, &mut nested_pins,
                    &mut resources, root),
                Err(UiSurfaceError::DependencyUnavailable(id)) if id == left.id
            ));
            let cycle = UiSurfaceRequest {
                id: left.id,
                ..root
            };
            assert!(matches!(
                cache.prepare_surface(
                    &ctx,
                    &mut renderer,
                    &mut nested_encoder,
                    &mut nested_pins,
                    &mut resources,
                    cycle
                ),
                Err(UiSurfaceError::DependencyDepth)
            ));
            assert_eq!(
                cache
                    .prepare_surface(
                        &ctx,
                        &mut renderer,
                        &mut nested_encoder,
                        &mut nested_pins,
                        &mut resources,
                        left
                    )
                    .unwrap(),
                UiSurfaceOutcome::Encoded,
            );
            let wrong = [
                UiSurfaceDependency {
                    generation: left.generation + 1,
                    ..root_dependencies[0]
                },
                root_dependencies[1],
            ];
            assert!(matches!(
                cache.prepare_surface(&ctx, &mut renderer, &mut nested_encoder, &mut nested_pins,
                    &mut resources, UiSurfaceRequest { dependencies: &wrong, ..root }),
                Err(UiSurfaceError::DependencyUnavailable(id)) if id == left.id
            ));
            assert_eq!(
                cache
                    .prepare_surface(
                        &ctx,
                        &mut renderer,
                        &mut nested_encoder,
                        &mut nested_pins,
                        &mut resources,
                        root
                    )
                    .unwrap(),
                UiSurfaceOutcome::Encoded,
            );
            assert!(cache.output(&renderer, root.id, root.generation).is_none());
            assert!(
                cache
                    .frame_output(renderer.surface_targets(), root.id, root.generation)
                    .is_some()
            );
            let actual_nested = read_pixels(&ctx, &renderer, nested_encoder, nested_pins);
            cache.mark_submitted(&mut renderer, &ctx);
            wait(&ctx);
            assert!(cache.output(&renderer, root.id, root.generation).is_some());
            assert_eq!(cache.stats().completed_passes, 2);
            let max_nested_difference = actual_nested
                .iter()
                .zip(&actual)
                .map(|(a, b)| a.abs_diff(*b))
                .max();
            assert!(
                max_nested_difference <= Some(1),
                "{format:?}: {max_nested_difference:?}"
            );

            // Spatial target uses independent Rgba8UnormSrgb format + full mipmap chain
            // regardless of the window swapchain format.
            let spatial_id = ExternalImageId::new();
            let spatial_req = UiSurfaceRequest {
                id: spatial_id,
                generation: 1,
                mesh: &left_mesh,
                dependencies: &[],
                logical_size: left_size,
                physical_size: [64, 64],
                target: UiSurfaceTargetSpec::spatial_default(),
            };
            let mut spatial_enc = encoder();
            let mut spatial_pins = pins();
            assert_eq!(
                cache
                    .prepare_surface(
                        &ctx,
                        &mut renderer,
                        &mut spatial_enc,
                        &mut spatial_pins,
                        &mut FrameResourceBudget::default(),
                        spatial_req,
                    )
                    .unwrap(),
                UiSurfaceOutcome::Encoded
            );
            let spatial_target = cache
                .frame_output(renderer.surface_targets(), spatial_id, 1)
                .unwrap()
                .clone();
            assert_eq!(spatial_target.format(), TextureFormat::Rgba8UnormSrgb);
            assert_eq!(spatial_target.mip_level_count(), 7);
            ctx.device_resources()
                .submit_tracked(spatial_enc.finish(), spatial_pins)
                .unwrap();
            cache.mark_submitted(&mut renderer, &ctx);
            wait(&ctx);

            assert!(validation.pop().await.is_none());
        }
    });
}
