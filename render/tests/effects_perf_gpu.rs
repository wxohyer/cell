//! Opt-in native timing of the production renderer, using the generated acceptance effect asset.
//! Run with CELL_EFFECT_PERF_SOURCE=/.../sources/effects/EngineCycle.celleffect and --ignored.
//! No production instrumentation, scene author writes, dependency upgrades or synthetic simulation.
#![cfg(not(target_arch = "wasm32"))]
use cell_3d::{
    asset::{AssetData, AssetDocument, DecodedTextureMip},
    effects::{EffectInstance, EffectResourceSource, ResourceKind},
    projection::WorldBounds,
    runtime::TimeSample,
};
use render::{effects::*, three_d::OrbitCamera};
use std::{path::PathBuf, sync::Arc, time::Instant};
const WIDTH: u32 = 1920;
const HEIGHT: u32 = 1080;
const WARM: usize = 120;
const SAMPLES: usize = 240;
// Three ordinary particle-bearing snapshots plus a particle-free compression UV layer.
// These remain production analytical samples, not duplicated GPU records or changed emitter rates.
const PHASES: [f64; 4] = [120., 180., 840., 360.];

#[test]
#[ignore = "requires an explicit generated acceptance asset and real GPU; emits timing JSON"]
fn effects_production_overlay_timestamps_1080p() {
    pollster::block_on(benchmark());
}
async fn benchmark() {
    let path =
        PathBuf::from(std::env::var_os("CELL_EFFECT_PERF_SOURCE").expect(
            "set CELL_EFFECT_PERF_SOURCE to the generated acceptance EngineCycle.celleffect",
        ));
    assert_eq!(
        path.file_name().and_then(|s| s.to_str()),
        Some("EngineCycle.celleffect")
    );
    let bytes = std::fs::read(&path).expect("read generated Effect descriptor");
    let AssetData::Effect(asset) = AssetDocument::decode(&bytes)
        .expect("validate production Effect descriptor")
        .data
    else {
        panic!("not an Effect")
    };
    let program = asset.compile().expect("compile production EffectProgram");
    let texture_dir = path.parent().unwrap().parent().unwrap().join("textures");
    let mut resources = EffectRenderResources::default();
    let mut decoded_bytes = 0usize;
    for resource in &asset.resources {
        assert_eq!(
            resource.kind,
            ResourceKind::Texture,
            "this acceptance workload has procedural proxy geometry"
        );
        let EffectResourceSource::Alias { alias } = &resource.source else {
            panic!("benchmark expects the source descriptor, not a private project snapshot")
        };
        let name = match alias.as_str() {
            "fx.smoke" => "smoke.png",
            "fx.spark" => "spark.png",
            "fx.flow" => "flow.png",
            "fx.flame-atlas" => "flame-atlas.png",
            _ => panic!("unexpected acceptance alias"),
        };
        let png = std::fs::read(texture_dir.join(name)).expect("read generated texture source");
        let image = image::load_from_memory(&png)
            .expect("decode generated source PNG")
            .into_rgba8();
        let (width, height) = image.dimensions();
        let rgba8 = image.into_raw();
        decoded_bytes += rgba8.len();
        resources.textures.insert(
            resource.id.clone(),
            Arc::new(DecodedTextureMip {
                width,
                height,
                pixels: cell_3d::asset::TexturePixels::Rgba8Unorm(rgba8),
            }),
        );
    }
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions::default())
        .await
        .expect("native offscreen GPU adapter");
    let info = adapter.get_info();
    let timestamp_supported = adapter.features().contains(wgpu::Features::TIMESTAMP_QUERY);
    let encoder_timestamps = timestamp_supported
        && adapter
            .features()
            .contains(wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS);
    eprintln!(
        "GPU {:?}; timestamp_query={timestamp_supported}, encoder_timestamps={encoder_timestamps}",
        info
    );
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            label: Some("effect.perf.timestamp-device"),
            required_features: if timestamp_supported {
                wgpu::Features::TIMESTAMP_QUERY
                    | if encoder_timestamps {
                        wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS
                    } else {
                        wgpu::Features::empty()
                    }
            } else {
                wgpu::Features::empty()
            },
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        })
        .await
        .expect("create benchmark device with explicit supported query feature");
    let device = Arc::new(device);
    let mut renderer = EffectRenderer::new(device.clone(), EffectRenderLimits::default());
    let mut orbit = OrbitCamera::default();
    orbit
        .fit(
            Some(WorldBounds {
                min: [-0.13, 0.12, -0.07],
                max: [0.13, 0.29, 0.07],
            }),
            math::Vec2::new(WIDTH as f32, HEIGHT as f32),
        )
        .unwrap();
    let basis = orbit.basis();
    let camera = EffectCamera {
        scene: orbit
            .camera(math::Vec2::new(WIDTH as f32, HEIGHT as f32))
            .unwrap(),
        right: basis.right,
        up: basis.up,
    };
    let size = wgpu::Extent3d {
        width: WIDTH,
        height: HEIGHT,
        depth_or_array_layers: 1,
    };
    let color = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("effect.perf.hdr"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let depth = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("effect.perf.depth"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let color_view = color.create_view(&Default::default());
    let depth_view = depth.create_view(&Default::default());
    let query = timestamp_supported.then(|| {
        device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("effect.perf.pass-timestamps"),
            ty: wgpu::QueryType::Timestamp,
            count: 2,
        })
    });
    let resolve = timestamp_supported.then(|| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("effect.perf.query-resolve"),
            size: 16,
            usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        })
    });
    let readback = timestamp_supported.then(|| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("effect.perf.query-readback"),
            size: 16,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    });
    let timestamp_period = queue.get_timestamp_period() as f64;
    let mut cpu_prepare = Vec::with_capacity(SAMPLES);
    let mut cpu_evaluate = Vec::with_capacity(SAMPLES);
    let mut gpu = Vec::with_capacity(SAMPLES);
    let mut completion_wall = Vec::with_capacity(SAMPLES);
    let mut draws = Vec::with_capacity(SAMPLES);
    let mut uploads = Vec::with_capacity(SAMPLES);
    let mut particles = Vec::with_capacity(SAMPLES);
    let mut surfaces = Vec::with_capacity(SAMPLES);
    let mut texture_upload_total = 0u64;
    let mut geometry_upload_total = 0u64;
    let mut retained = None;
    let mut invalid_timestamp_samples = 0usize;
    let mut first_invalid_timestamp = None;
    let mut query_active = timestamp_supported;
    let mut warmup_invalid_timestamp_samples = 0usize;
    for frame_index in 0..WARM + SAMPLES {
        let query_this_frame = query_active;
        let start = Instant::now();
        // A one-tick bounded sampling window gives real changing samples without sliding into a
        // different teaching stage. Each frame is freshly evaluated; no cached-frame shortcut.
        let fraction = (frame_index % 32) as f64 / 32.;
        let frames: Vec<_> = PHASES
            .iter()
            .map(|phase| {
                program
                    .evaluate(
                        TimeSample::from_ticks(phase + fraction, frame_index as u64).unwrap(),
                        &EffectInstance::default(),
                    )
                    .unwrap()
            })
            .collect();
        let eval_ms = start.elapsed().as_secs_f64() * 1000.;
        let inputs: Vec<_> = frames
            .iter()
            .enumerate()
            .map(|(index, frame)| EffectRenderInput {
                instance_id: index as u64,
                frame,
                resources: &resources,
            })
            .collect();
        let start = Instant::now();
        let prepared = renderer.prepare(&queue, &inputs, camera).unwrap();
        let prepare_ms = start.elapsed().as_secs_f64() * 1000.;
        let stats = prepared.stats();
        assert!(
            (200..=250).contains(&stats.particles),
            "workload changed: {} particles, expected 200-250",
            stats.particles
        );
        assert_eq!(
            stats.surfaces, 1,
            "workload must keep exactly one real UV proxy surface"
        );
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            // Clear outside the timestamp interval. No opaque meshes or presentation are charged
            // to the isolated effect GPU pass; all particles remain unoccluded for this workload.
            let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("effect.perf.untimed-clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        }
        if encoder_timestamps && query_this_frame {
            encoder.write_timestamp(query.as_ref().unwrap(), 0);
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("effect.perf.timed-production-overlay"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: None,
                    stencil_ops: None,
                }),
                timestamp_writes: query
                    .as_ref()
                    .filter(|_| query_this_frame && !encoder_timestamps)
                    .map(|query_set| wgpu::RenderPassTimestampWrites {
                        query_set,
                        beginning_of_pass_write_index: Some(0),
                        end_of_pass_write_index: Some(1),
                    }),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            renderer.encode(&prepared, &mut pass);
        }
        if encoder_timestamps && query_this_frame {
            encoder.write_timestamp(query.as_ref().unwrap(), 1);
        }
        if query_this_frame
            && let (Some(query), Some(resolve), Some(readback)) = (&query, &resolve, &readback)
        {
            encoder.resolve_query_set(query, 0..2, resolve, 0);
            encoder.copy_buffer_to_buffer(resolve, 0, readback, 0, 16);
        }
        let commands = encoder.finish();
        let start = Instant::now();
        queue.submit(Some(commands));
        let receiver = readback
            .as_ref()
            .filter(|_| query_this_frame)
            .map(|buffer| {
                let (tx, rx) = flume::bounded(1);
                buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
                    tx.send(r).unwrap();
                });
                rx
            });
        device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(10)),
            })
            .unwrap();
        let wall_ms = start.elapsed().as_secs_f64() * 1000.;
        let gpu_ms = if let (Some(buffer), Some(receiver)) = (&readback, receiver) {
            receiver.recv_async().await.unwrap().unwrap();
            let data = buffer
                .slice(..)
                .get_mapped_range()
                .expect("GPU readback range must be mapped");
            let begin = u64::from_le_bytes(data[0..8].try_into().unwrap());
            let end = u64::from_le_bytes(data[8..16].try_into().unwrap());
            if frame_index < 3 || frame_index == WARM {
                eprintln!(
                    "timestamp_probe frame={frame_index} begin={begin} end={end} period_ns={timestamp_period}"
                );
            }
            let value = if end > begin && begin != 0 {
                Some((end - begin) as f64 * timestamp_period / 1_000_000.)
            } else {
                if frame_index >= WARM {
                    invalid_timestamp_samples += 1;
                } else {
                    warmup_invalid_timestamp_samples += 1;
                    if warmup_invalid_timestamp_samples >= 3 {
                        query_active = false;
                        eprintln!(
                            "timestamp probe failed three warmup samples; disabling invalid query instrumentation before measurement; recording completion wall upper bound only"
                        );
                    }
                }
                first_invalid_timestamp.get_or_insert((begin, end));
                None
            };
            drop(data);
            buffer.unmap();
            value
        } else {
            None
        };
        if frame_index >= WARM {
            cpu_evaluate.push(eval_ms);
            cpu_prepare.push(prepare_ms);
            completion_wall.push(wall_ms);
            if let Some(ms) = gpu_ms {
                gpu.push(ms);
            }
            draws.push(stats.draw_calls as f64);
            uploads.push(stats.frame_upload_bytes as f64);
            particles.push(stats.particles as f64);
            surfaces.push(stats.surfaces as f64);
            texture_upload_total += stats.texture_upload_bytes;
            geometry_upload_total += stats.geometry_upload_bytes;
        }
        // Preserve the normal old/new frame replacement lifetime while preparing the next sample.
        retained = Some(prepared);
    }
    let visible_pixels = visible_pixels(&device, &queue, &color).await;
    assert!(
        visible_pixels > 100,
        "benchmark camera must actually render visible effect fragments"
    );
    assert_eq!(
        texture_upload_total, 0,
        "warm texture cache must remain stable"
    );
    assert_eq!(
        geometry_upload_total, 0,
        "warm geometry cache must remain stable"
    );
    let (texture_bytes, geometry_bytes) = renderer.resident_bytes();
    drop(retained);
    renderer.clear_unused();
    assert_eq!(renderer.resident_bytes(), (0, 0));
    let gpu_summary = if gpu.len() == SAMPLES {
        format!(
            "{{\"p50\":{:.6},\"p95\":{:.6},\"min\":{:.6},\"max\":{:.6}}}",
            percentile(&gpu, 0.5),
            percentile(&gpu, 0.95),
            percentile(&gpu, 0.),
            percentile(&gpu, 1.)
        )
    } else {
        "null".to_owned()
    };
    println!(
        "FX_PERF_JSON {{\"schema\":\"cell.effects.gpu-perf.v1\",\"build_profile\":{},\"source\":{},\"source_descriptor_bytes\":{},\"decoded_texture_bytes\":{},\"adapter\":{},\"backend\":{},\"timestamp_query_supported\":{},\"timestamp_period_ns\":{},\"timestamp_method\":{},\"valid_timestamp_samples\":{},\"invalid_timestamp_samples\":{},\"warmup_invalid_timestamp_samples\":{},\"queries_active_after_warmup\":{},\"first_invalid_timestamp_including_warmup\":{},\"visible_effect_pixels\":{},\"gpu_overlay_ms\":{},\"fallback_reason\":{},\"warmup_frames\":{},\"sample_frames\":{},\"viewport\":[{},{}],\"effect_instances\":4,\"sample_phase_ticks\":[120,180,840,360],\"sample_jitter_ticks\":[0,0.96875],\"particles_min\":{},\"particles_max\":{},\"surfaces\":{},\"cpu_evaluate_ms\":{{\"p50\":{:.6},\"p95\":{:.6}}},\"cpu_prepare_ms\":{{\"p50\":{:.6},\"p95\":{:.6}}},\"queue_completion_wall_ms\":{{\"p50\":{:.6},\"p95\":{:.6}}},\"draw_calls\":{{\"p50\":{},\"p95\":{}}},\"frame_upload_bytes\":{{\"p50\":{},\"p95\":{}}},\"measured_texture_upload_bytes\":{},\"measured_geometry_upload_bytes\":{},\"resident_texture_bytes\":{},\"resident_geometry_bytes\":{},\"scope\":\"unoccluded production EffectRenderer overlay only; no scene meshes, display mapping or present; completion wall includes clear, submission and CPU wait; query resolve only when queries are active\"}}",
        quote(if cfg!(debug_assertions) {
            "debug"
        } else {
            "optimized"
        }),
        quote(&path.to_string_lossy()),
        bytes.len(),
        decoded_bytes,
        quote(&info.name),
        quote(&format!("{:?}", info.backend)),
        timestamp_supported,
        timestamp_period,
        quote(if encoder_timestamps {
            "encoder boundaries around overlay"
        } else {
            "render pass stage boundaries"
        }),
        gpu.len(),
        invalid_timestamp_samples,
        warmup_invalid_timestamp_samples,
        query_active,
        first_invalid_timestamp
            .map(|(begin, end)| format!("[{begin},{end}]"))
            .unwrap_or_else(|| "null".into()),
        visible_pixels,
        gpu_summary,
        if !timestamp_supported {
            "\"adapter lacks TIMESTAMP_QUERY; queue completion wall is an upper bound, not GPU timing\""
        } else if gpu.len() != SAMPLES {
            "\"adapter exposes TIMESTAMP_QUERY but returns incomplete or zero query intervals; no GPU percentile claimed; queue completion wall is an upper bound\""
        } else {
            "null"
        },
        WARM,
        SAMPLES,
        WIDTH,
        HEIGHT,
        percentile(&particles, 0.),
        percentile(&particles, 1.),
        percentile(&surfaces, 0.5),
        percentile(&cpu_evaluate, 0.5),
        percentile(&cpu_evaluate, 0.95),
        percentile(&cpu_prepare, 0.5),
        percentile(&cpu_prepare, 0.95),
        percentile(&completion_wall, 0.5),
        percentile(&completion_wall, 0.95),
        percentile(&draws, 0.5),
        percentile(&draws, 0.95),
        percentile(&uploads, 0.5),
        percentile(&uploads, 0.95),
        texture_upload_total,
        geometry_upload_total,
        texture_bytes,
        geometry_bytes
    );
}
fn percentile(values: &[f64], quantile: f64) -> f64 {
    let mut values = values.to_vec();
    values.sort_by(f64::total_cmp);
    values[((values.len() - 1) as f64 * quantile).ceil() as usize]
}
fn quote(value: &str) -> String {
    let mut result = String::from("\"");
    for c in value.chars() {
        match c {
            '"' => result.push_str("\\\""),
            '\\' => result.push_str("\\\\"),
            '\n' => result.push_str("\\n"),
            '\r' => result.push_str("\\r"),
            '\t' => result.push_str("\\t"),
            c if c < ' ' => result.push_str(&format!("\\u{:04x}", c as u32)),
            c => result.push(c),
        }
    }
    result.push('"');
    result
}

async fn visible_pixels(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    color: &wgpu::Texture,
) -> usize {
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("effect.perf.final-visibility"),
        size: (WIDTH * HEIGHT * 8) as u64,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: color,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(WIDTH * 8),
                rows_per_image: Some(HEIGHT),
            },
        },
        wgpu::Extent3d {
            width: WIDTH,
            height: HEIGHT,
            depth_or_array_layers: 1,
        },
    );
    queue.submit(Some(encoder.finish()));
    let (tx, rx) = flume::bounded(1);
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            tx.send(result).unwrap();
        });
    device
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(10)),
        })
        .unwrap();
    rx.recv_async().await.unwrap().unwrap();
    let pixels = buffer
        .slice(..)
        .get_mapped_range()
        .expect("GPU readback range must be mapped");
    let count = pixels
        .as_chunks::<8>()
        .0
        .iter()
        .filter(|p| p[..6].iter().any(|b| *b != 0))
        .count();
    drop(pixels);
    buffer.unmap();
    count
}
