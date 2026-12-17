//! Real 60 Hz solver + camera + submit/receipt harness. No model, UI or app startup.
use super::*;
use crate::{
    effects::{EffectRenderInput, EffectRenderResources},
    three_d::{StaticSceneRenderer, StaticSceneView},
};
use cell_3d::effects::{EffectFrame, FireSimulationDefinition};
use std::time::Instant;
use wgpu::{BufferUsages as B, TextureUsages as T};

struct Timer {
    queries: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    map: wgpu::Buffer,
}

fn read(ctx: &RenderContext<'_>, buffer: &wgpu::Buffer) -> Vec<u8> {
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, |r| r.unwrap());
    ctx.device()
        .poll(wgpu::PollType::wait_indefinitely())
        .unwrap();
    let bytes = buffer.slice(..).get_mapped_range().unwrap().to_vec();
    buffer.unmap();
    bytes
}

fn percentiles(mut values: Vec<f64>) -> Option<[f64; 2]> {
    values.sort_by(f64::total_cmp);
    (!values.is_empty()).then(|| [50, 95].map(|q| values[(values.len() * q).div_ceil(100) - 1]))
}

#[test]
#[ignore = "runs real 1/2/4-domain sparse simulations, camera, motion and readback"]
fn fire_temporal_profile_presented_domains() {
    let env = |name: &str, initial: usize, max: usize| {
        std::env::var(name)
            .ok()
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(initial)
            .clamp(1, max)
    };
    let frames = env("CELL_FIRE_PROFILE_FRAMES", 8, 600);
    let edge = env("CELL_FIRE_PROFILE_EDGE", 64, 2048).next_multiple_of(32) as u32;
    // The optional three snapshots compare against the same frozen High
    // field without history. Never change the original timing or golden frames.
    let sample_target = std::env::var("CELL_FIRE_PROFILE_TARGET")
        .ok()
        .map(|v| v.parse::<u64>().expect("invalid CELL_FIRE_PROFILE_TARGET"));
    let warm = 4;
    // Keep the default reference profile unchanged. Opt into frequent odd
    // cycle boundaries to exercise the same solver and presentation assertions.
    let duration_ticks = if std::env::var_os("CELL_FIRE_PROFILE_WRAP").is_some() {
        15
    } else {
        7200
    };
    let instance = Arc::new(wgpu::Instance::new(
        wgpu::InstanceDescriptor::new_without_display_handle(),
    ));
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    let timing = wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
    let timestamps = adapter.features().contains(timing);
    eprintln!(
        "fire temporal {:?} debug_assertions={} seed=3 edge={edge} warmup={warm} frames={frames} encoder_timestamps={timestamps}",
        adapter.get_info(),
        cfg!(debug_assertions)
    );
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_features: crate::fire_preview::OPTIONAL_FEATURES
            | if timestamps {
                timing
            } else {
                wgpu::Features::empty()
            },
        required_limits: wgpu::Limits::default().using_resolution(adapter.limits()),
        ..Default::default()
    }))
    .unwrap();
    let ctx = RenderContext::new(instance, device, queue, None, None);
    let device = ctx.device();
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let renderer = StaticSceneRenderer::new(&ctx, Default::default());
    let mut view = StaticSceneView::new(&renderer, Default::default());
    assert!(!view.accepts_effect_lights());
    let size = wgpu::Extent3d {
        width: edge,
        height: edge,
        depth_or_array_layers: 1,
    };
    let texture = |format, extra| {
        device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("fire.profile"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: T::RENDER_ATTACHMENT | extra,
                view_formats: &[],
            })
            .create_view(&Default::default())
    };
    let hdr = texture(wgpu::TextureFormat::Rgba16Float, T::COPY_SRC);
    let depth = texture(wgpu::TextureFormat::Depth32Float, T::TEXTURE_BINDING);
    let buffer = |size, usage| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage,
            mapped_at_creation: false,
        })
    };
    let pixels = buffer(8 * u64::from(edge).pow(2), B::COPY_DST | B::MAP_READ);
    let timer = timestamps.then(|| Timer {
        queries: device.create_query_set(&wgpu::QuerySetDescriptor {
            label: None,
            ty: wgpu::QueryType::Timestamp,
            count: 2,
        }),
        resolve: buffer(16, B::QUERY_RESOLVE | B::COPY_SRC),
        map: buffer(16, B::COPY_DST | B::MAP_READ),
    });
    let mut definition = FireSimulationDefinition::default();
    definition.grid.max_voxels = 65536;
    let definition = Arc::new(definition);
    let resources = EffectRenderResources::default();
    let selected = std::env::var("CELL_FIRE_PROFILE_DOMAINS").unwrap_or_else(|_| "1,2,4".into());
    let domains = selected
        .split(',')
        .map(|n| match n.trim() {
            "1" => 1,
            "2" => 2,
            "4" => 4,
            _ => panic!("CELL_FIRE_PROFILE_DOMAINS must list 1, 2, or 4"),
        })
        .collect::<Vec<usize>>();
    for count in [1, 2, 4].into_iter().filter(|c| domains.contains(c)) {
        eprintln!("starting {count} domains");
        let mut fire = SceneFireRenderer::default();
        let mut frame = EffectFrame::default();
        for i in 0..count {
            let x = (i as f64 - (count - 1) as f64 * 0.5) * 0.23;
            frame.fire.push(FireDraw {
                system: LocalId::new(format!("temporal-{i}")).unwrap(),
                definition: definition.clone(),
                path_sampler: Default::default(),
                seed: 3,
                cycle: 0,
                request_generation: 0,
                duration_ticks,
                phase_ticks: 0.,
                local_wind: Default::default(),
                particle_tracks: Default::default(),
                local_to_world: [
                    [1., 0., 0., 0.],
                    [0., 1., 0., 0.],
                    [0., 0., 1., 0.],
                    [x, 0., 0., 1.],
                ],
                tint: if i % 2 == 0 {
                    [1., 0.4, 0.2, 1.]
                } else {
                    [0.2, 0.5, 1., 1.]
                },
            });
        }
        let mut host_ms = vec![];
        let mut camera_ms = vec![];
        let mut peak = 0;
        let mut reused = 0;
        let last = frames + warm;
        let mut baseline_limit = 0;
        let mut fixed = vec![];
        let mut limited = vec![];
        let snapshots = if sample_target.is_some() { 9 } else { 6 };
        for i in 0..last + snapshots {
            let snapshot = i.saturating_sub(last);
            let measure = (warm..last).contains(&i);
            let mut options = FireViewOptions::default();
            if snapshot == 3 || snapshot >= 6 {
                options.max_history_bytes = 0;
            }
            if matches!(snapshot, 6 | 7) {
                options.joint_sample_target = sample_target;
            }
            let quality = match snapshot {
                1 => QualityProfile::Balanced,
                2 => QualityProfile::Low,
                _ => QualityProfile::High,
            };
            let occluded = snapshot == 4;
            let cut = snapshot == 5;
            let camera = StaticCamera {
                view_projection: Mat4::perspective_rh(0.76, 1., 0.05, 25.).to_cols_array_2d(),
                origin: [
                    if cut {
                        120.
                    } else {
                        0.005 * (i.min(last) % 16) as f64
                    },
                    0.6,
                    3.,
                ],
                forward: [0., 0., -1.],
            };
            for draw in &mut frame.fire {
                let ticks = 2 * (i + 1).min(last);
                draw.cycle = (ticks / draw.duration_ticks as usize) as i64;
                draw.phase_ticks = (ticks % draw.duration_ticks as usize) as f64;
            }
            let mut pins = ctx.device_resources().new_frame().unwrap();
            let mut encoder = device.create_command_encoder(&Default::default());
            drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &hdr,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth,
                    stencil_ops: None,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(if occluded { 0. } else { 1. }),
                        store: wgpu::StoreOp::Store,
                    }),
                }),
                ..Default::default()
            }));
            view.set_raster_quality(quality);
            fire.configure_history(&ctx, renderer.consumer(), options, None, 0);
            let start = Instant::now();
            if let Some(t) = &timer {
                encoder.write_timestamp(&t.queries, 0);
            }
            assert!(
                fire.prepare(
                    &ctx,
                    &[EffectRenderInput {
                        instance_id: 99,
                        frame: &frame,
                        resources: &resources
                    }],
                    &mut encoder,
                    camera,
                    &mut view,
                    quality
                )
                .unwrap()
            );
            fire.encode(&mut encoder, camera, &hdr, &depth).unwrap();
            if let Some(t) = &timer {
                encoder.write_timestamp(&t.queries, 1);
                encoder.resolve_query_set(&t.queries, 0..2, &t.resolve, 0);
                encoder.copy_buffer_to_buffer(&t.resolve, 0, &t.map, 0, 16);
            }
            if i >= last {
                encoder.copy_texture_to_buffer(
                    hdr.texture().as_image_copy(),
                    wgpu::TexelCopyBufferInfo {
                        buffer: &pixels,
                        layout: wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(8 * edge),
                            rows_per_image: Some(edge),
                        },
                    },
                    size,
                );
            }
            fire.pin_history(&mut pins).unwrap();
            fire.mark_encoded(true);
            ctx.device_resources()
                .submit_tracked(encoder.finish(), pins)
                .unwrap();
            fire.presented();
            fire.presented(); // duplicate receipt must not affect the next simulation step
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let elapsed = start.elapsed().as_secs_f64() * 1000.;
            let stats = fire.presented_stats().unwrap();
            peak = peak.max(stats.estimated_bytes);
            if i > 0 {
                assert_eq!(stats.layers.len(), count);
                assert!(
                    stats
                        .layers
                        .iter()
                        .all(|s| s.simulation_step == i.min(last) as u32)
                );
            }
            if measure {
                reused += usize::from(stats.history_reset.is_none());
                host_ms.push(elapsed);
                if let Some(t) = &timer {
                    let times = read(&ctx, &t.map);
                    let [a, b]: [u64; 2] = bytemuck::pod_read_unaligned(&times);
                    camera_ms.push(
                        b.saturating_sub(a) as f64 * ctx.queue().get_timestamp_period() as f64
                            / 1e6,
                    );
                }
            }
            if i >= last {
                let data = read(&ctx, &pixels);
                let lit = data
                    .chunks_exact(8)
                    .filter(|v| v[..6].iter().any(|&x| x != 0))
                    .count();
                assert_eq!(
                    lit == 0,
                    occluded || cut,
                    "domains={count} snapshot={snapshot} lit={lit}"
                );
                assert!(data.chunks_exact(8).all(|v| v[6..] == [0, 0x3c]));
                let name = format!("07b-{count}-{snapshot}-{edge}.rgba16f");
                if snapshot < 6
                    && let Some(path) = std::env::var_os("CELL_FIRE_PROFILE_REFERENCE")
                {
                    // Compare before writing any new output. Equal dimensions
                    // alone are not enough to establish pixel equivalence.
                    let path = std::path::Path::new(&path).join(&name);
                    let reference = std::fs::read(&path)
                        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
                    assert_eq!(reference.len(), data.len(), "{name}");
                    if let Some(byte) = data.iter().zip(&reference).position(|(a, b)| a != b) {
                        panic!(
                            "{name} differs at pixel {}, byte {}: expected {}, got {}",
                            byte / 8,
                            byte % 8,
                            reference[byte],
                            data[byte],
                        );
                    }
                }
                if let Some(path) = std::env::var_os("CELL_LIGHT_QA") {
                    std::fs::write(std::path::Path::new(&path).join(name), &data).unwrap();
                }
                match snapshot {
                    0 => {
                        baseline_limit = stats.layers[0].ray_limit;
                        eprintln!("domains={count} frozen {stats:?}");
                    }
                    1 => assert!(stats.layers[0].ray_limit <= baseline_limit),
                    2 => assert_eq!(stats.history_reset, Some("low_quality")),
                    3 => {
                        assert_eq!(stats.history_reset, Some("budget"));
                        if sample_target.is_some() {
                            fixed = data;
                        }
                    }
                    5 => assert_eq!(stats.history_reset, Some("invisible")),
                    6 => {
                        assert_eq!(stats.history_reset, Some("budget"));
                        if count == 1 {
                            assert!(stats.joint.is_none());
                            assert!(fixed == data, "joint budget affected the single medium");
                        } else {
                            let joint = stats.joint.unwrap();
                            assert_eq!(joint.sample_target, sample_target);
                            assert!(joint.estimated_samples <= joint.baseline_samples);
                            if sample_target.unwrap() <= 1 {
                                assert!(joint.over_target);
                                assert_eq!((joint.base_divisor, joint.divisor), (2, 4));
                                assert_eq!(joint.size, [edge.div_ceil(4); 2]);
                                assert!(
                                    stats
                                        .layers
                                        .iter()
                                        .all(|s| s.ray_limit == 8 && s.lod_ray_limit > 8)
                                );
                                assert!(fixed != data, "camera budget did not alter actual HDR");
                            }
                        }
                        eprintln!("domains={count} limited {stats:?}");
                        limited = data;
                    }
                    7 => assert!(limited == data, "frozen joint budget drifted"),
                    8 => assert!(
                        fixed == data,
                        "disabling the joint budget must restore the frozen field"
                    ),
                    _ => {}
                }
                assert!(!fire.pending(), "paused view must sleep");
            }
        }
        assert!(reused > 0);
        eprintln!(
            "07b domains={count} seed=3 warmup={warm} frames={frames} edge={edge} reuse_eligible={reused} estimate_peak_bytes={peak} host_with_solver_p50_p95_ms={:?} camera_gpu_p50_p95_ms={:?}",
            percentiles(host_ms),
            percentiles(camera_ms)
        );
    }
    assert!(pollster::block_on(scope.pop()).is_none());
}
