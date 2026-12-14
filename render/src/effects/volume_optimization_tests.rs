//! Actual HDR GPU readbacks of production volume encode against the frozen original WGSL.
//! Preparation, mask/depth inputs, pipeline state and command loop are shared, not reimplemented.
use super::*;
use crate::core::{
    device_resources::DeviceResources,
    frame_resources::{FrameResourceBudget, FrameResourceLimits},
    resource_budget::{ConsumerBudgetLimits, ConsumerKind},
    upload_scheduler::{UploadPumpReport, UploadScheduler},
};
use crate::three_d::StaticCamera;
use cell_3d::{
    asset::*,
    effects::{
        EffectFrame, VolumeDraw, VolumeFlowDraw, VolumeFlowNode, VolumeIgnitionDraw,
        VolumeOccluderDraw,
    },
};
use std::{collections::BTreeMap, sync::Arc};
const WIDTH: u32 = 32;
const ORIGINAL: &str = include_str!("../../tests/fixtures/volume-zero-work-v1/reference.wgsl");
fn id(value: &str) -> LocalId {
    LocalId::new(value).unwrap()
}

fn resources(width: u32, height: u32, rgba8: Vec<u8>) -> EffectRenderResources {
    EffectRenderResources {
        textures: BTreeMap::from([(
            id("image"),
            Arc::new(DecodedTextureMip {
                width,
                height,
                pixels: cell_3d::asset::TexturePixels::Rgba8Unorm(rgba8),
            }),
        )]),
        ..Default::default()
    }
}

fn camera() -> EffectCamera {
    EffectCamera {
        scene: StaticCamera {
            view_projection: [
                [1., 0., 0., 0.],
                [0., 1., 0., 0.],
                [0., 0., 1., 0.],
                [0., 0., 0., 1.],
            ],
            origin: [0.; 3],
            forward: [0., 0., -1.],
        },
        right: [1., 0., 0.],
        up: [0., 1., 0.],
    }
}

async fn managed_context() -> Arc<DeviceResources> {
    let descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    #[cfg(target_arch = "wasm32")]
    let descriptor = wgpu::InstanceDescriptor {
        backends: wgpu::Backends::BROWSER_WEBGPU,
        ..descriptor
    };
    let instance = Arc::new(wgpu::Instance::new(descriptor));
    let adapter = instance
        .request_adapter(&Default::default())
        .await
        .expect("managed FX needs real GPU");
    eprintln!("volume parity actual GPU: {:?}", adapter.get_info());
    #[cfg(target_os = "macos")]
    assert_eq!(
        adapter.get_info().backend,
        wgpu::Backend::Metal,
        "macOS volume parity requires the actual Metal backend"
    );
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        })
        .await
        .unwrap();
    DeviceResources::new(instance, device, queue, Default::default())
}

fn managed_renderer(domain: &Arc<DeviceResources>, bytes: u64) -> EffectRenderer {
    let consumer = domain
        .budget()
        .register_consumer(
            ConsumerKind::Asset,
            ConsumerBudgetLimits {
                max_working_set_bytes: bytes,
                max_resources: 128,
            },
        )
        .unwrap();
    EffectRenderer::with_consumer(domain.clone(), Default::default(), consumer).unwrap()
}

fn managed_camera() -> EffectCamera {
    let mut camera = camera();
    camera.scene.forward = [0., 0., 1.];
    camera.right = [-1., 0., 0.];
    camera
}

fn stream_budget(domain: &Arc<DeviceResources>, cpu: u64, upload: u64) -> FrameResourceBudget {
    let mut budget = FrameResourceBudget::new(FrameResourceLimits {
        cpu_prepare_bytes: cpu,
        upload_bytes: upload,
    });
    if UploadScheduler::shared(domain)
        .unwrap()
        .work_status()
        .queued_jobs
        > 0
        && upload >= 4
    {
        budget
            .protect_scheduler_upload((upload / 2).max(4))
            .unwrap();
    }
    budget
}

async fn pump_fx_frame(
    domain: &Arc<DeviceResources>,
    budget: &mut FrameResourceBudget,
) -> UploadPumpReport {
    let scheduler = UploadScheduler::shared(domain).unwrap();
    let cap = budget.begin_upload_pump().unwrap();
    let report = scheduler.pump(cap).unwrap();
    assert!(report.staging_bytes <= cap);
    assert!(
        report.blocked.is_none(),
        "unexpected test admission failure: {:?}",
        report.blocked
    );
    budget
        .finish_upload_pump(
            report.staging_bytes,
            report.payload_bytes,
            report.blocked.is_some(),
        )
        .unwrap();
    assert_eq!(budget.stats().upload_pump_calls, 1);
    let (tx, rx) = flume::bounded(1);
    domain.queue().on_submitted_work_done(move || {
        let _ = tx.send(());
    });
    #[cfg(not(target_arch = "wasm32"))]
    domain
        .device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(10)),
        })
        .unwrap();
    rx.recv_async().await.unwrap();
    scheduler.collect_completed();
    scheduler.collect_unused();
    report
}

fn test_volume() -> cell_3d::effects::VolumeDraw {
    use cell_3d::effects::*;
    let identity = [
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [0., 0., 0., 1.],
    ];
    VolumeDraw {
        id: id("gas"),
        local_to_world: identity,
        world_to_local: identity,
        bounds_min: [-0.8, -0.8, 0.1],
        bounds_max: [0.8, 0.8, 0.9],
        mask: VolumeMaskAtlas {
            texture: id("image"),
            dimensions: [2, 2, 2],
            columns: 2,
            rows: 1,
            bounds_min: [-0.8, -0.8, 0.1],
            bounds_max: [0.8, 0.8, 0.9],
        },
        ray_steps: 72,
        phase_seconds: 0.,
        seed: 512,
        tint: [1.; 4],
        intensity: 1.,
        chamber: VolumeChamberDraw {
            center_xz: [0., 0.5],
            radius: 2.,
            floor: -0.8,
            ceiling: 0.8,
            feather: [0.01, 0.01, 0.01],
            head_box: None,
            reference_height: 1.6,
            minimum_height: 0.01,
            fill: 1.,
            compression: 1.,
        },
        occluders: vec![],
        flows: vec![],
        noise: VolumeNoise {
            scale: 4.,
            advection: [0., 1., 0.],
            rotation_speed: 0.6,
            distortion_scale: 1.,
            distortion_strength: 1.,
            detail_scale: 6.,
            detail_advection: [0., 0.25, 0.],
            fill_threshold: 0.,
            fill_gain: 2.,
            flow_frequency: 6.,
            flow_twist: 18.,
        },
        optics: VolumeOptics {
            extinction: 2.,
            density: 1.,
            smoke_density: 1.,
            soot: 0.,
            billow: 0.,
            soot_color: [0.; 3],
            lighting: [0.38, 0.45, 0.24],
            lighting_noise_scale: 190.,
        },
        cold_color: [1., 0., 0.],
        smoke: 0.,
        ignition: None,
        light: None,
    }
}

async fn prepare_test_volume(
    domain: &Arc<DeviceResources>,
    renderer: &mut EffectRenderer,
    frame: &EffectFrame,
    resources: &EffectRenderResources,
) -> PreparedEffects {
    for _ in 0..16 {
        let mut budget = stream_budget(domain, 4096, 64 * 1024);
        let candidate = renderer
            .prepare_managed_with_budget(
                &[EffectRenderInput {
                    instance_id: 1,
                    frame,
                    resources,
                }],
                managed_camera(),
                &mut budget,
            )
            .unwrap();
        pump_fx_frame(domain, &mut budget).await;
        if let Some(candidate) = candidate {
            assert!(renderer.resource_warnings().is_empty());
            assert_eq!(candidate.stats().volumes, frame.volumes.len());
            return candidate;
        }
    }
    panic!("bounded mask upload did not complete");
}

fn flow(y: f64, radius: f64) -> VolumeFlowDraw {
    VolumeFlowDraw {
        nodes: vec![
            VolumeFlowNode {
                position: [-0.7, y, 0.5],
                radius,
                travel: 0.,
                arc: 0.,
                speed: 1.,
            },
            VolumeFlowNode {
                position: [0., y, 0.5],
                radius,
                travel: 0.7,
                arc: 0.7,
                speed: 1.,
            },
            VolumeFlowNode {
                position: [0.7, y, 0.5],
                radius,
                travel: 1.4,
                arc: 1.4,
                speed: 1.,
            },
        ],
        envelope: 1.,
        clock: 0.23,
        reversed: false,
        entrance_fade: [0., 0.1],
        concentration: [0.4, 1.],
        density: 1.5,
    }
}
fn ignition() -> VolumeIgnitionDraw {
    VolumeIgnitionDraw {
        point: [0., 0., 0.5],
        elapsed_seconds: 0.4,
        front_rate: 3.,
        distance_scale: 2.,
        turbulence: 0.7,
        bias: 0.1,
        heat: 1.,
        warm_color: [2.8, 0.3, 0.025],
        hot_color: [4.5, 2.4, 0.7],
    }
}
async fn capture(
    domain: &Arc<DeviceResources>,
    renderer: &EffectRenderer,
    prepared: &PreparedEffects,
    reference: Option<&wgpu::RenderPipeline>,
    depth: f32,
    background: [f64; 4],
) -> Vec<u8> {
    let device = domain.device();
    let size = wgpu::Extent3d {
        width: WIDTH,
        height: WIDTH,
        depth_or_array_layers: 1,
    };
    let color = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("volume.parity.hdr"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let z = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("volume.parity.opaque-depth-snapshot"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let hdr = color.create_view(&Default::default());
    let z_view = z.create_view(&Default::default());
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("volume.parity.rgba16f-readback"),
        size: u64::from(WIDTH * WIDTH * 8),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("volume.parity.actual-clear"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &hdr,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: background[0],
                        g: background[1],
                        b: background[2],
                        a: background[3],
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &z_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(depth),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
    }
    renderer
        .encode_with_depth_pipeline(prepared, &mut encoder, &hdr, &z_view, reference)
        .unwrap();
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &color,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(WIDTH * 8),
                rows_per_image: Some(WIDTH),
            },
        },
        size,
    );
    let mut pins = domain.new_frame().unwrap();
    prepared.pin_frame(&mut pins).unwrap();
    domain.submit_tracked(encoder.finish(), pins).unwrap();
    let (tx, rx) = flume::bounded(1);
    buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    device
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(20)),
        })
        .unwrap();
    rx.recv_async().await.unwrap().unwrap();
    let pixels = buffer.slice(..).get_mapped_range().unwrap().to_vec();
    buffer.unmap();
    pixels
}
fn same_pixels(name: &str, actual: &[u8], expected: &[u8]) {
    assert_eq!(actual.len(), expected.len());
    let first = actual.iter().zip(expected).position(|(a, b)| a != b);
    assert!(
        first.is_none(),
        "{name}: HDR RGBA16F differs at byte {:?}; actual {:?}, reference {:?}",
        first,
        first.map(|i| &actual[i / 8 * 8..i / 8 * 8 + 8]),
        first.map(|i| &expected[i / 8 * 8..i / 8 * 8 + 8])
    );
}
#[test]
#[ignore = "requires actual GPU; production original/candidate WGSL pixel equivalence"]
fn volume_empty_work_matches_original_shader_actual_hdr_pixels() {
    pollster::block_on(async {
        let domain = managed_context().await;
        let scope = domain
            .device()
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let mut renderer = managed_renderer(&domain, 8 * 1024 * 1024);
        let white = resources(4, 2, [255; 4].repeat(8));
        let black = resources(4, 2, [0, 0, 0, 255].repeat(8));
        let low = resources(4, 2, [1, 1, 1, 255].repeat(8));
        let high = resources(4, 2, [2, 2, 2, 255].repeat(8));
        let ramp = resources(
            4,
            2,
            [[1, 1, 1, 255], [2, 2, 2, 255]]
                .into_iter()
                .cycle()
                .take(8)
                .flatten()
                .collect(),
        );
        let base = test_volume();
        let mut cases = vec![("chamber-only", base.clone(), 1., 0)];
        let mut v = base.clone();
        v.chamber.fill = 0.;
        cases.push(("no-density", v, 1., 0));
        let mut v = base.clone();
        v.chamber.fill = 0.;
        v.flows = vec![flow(0., 0.15)];
        cases.push(("flow-only", v.clone(), 1., 0));
        v.ignition = Some(ignition());
        cases.push(("flow-only-ignition-needs-detail", v, 1., 0));
        let mut v = base.clone();
        v.smoke = 1.;
        v.optics.soot = 0.7;
        v.flows = vec![flow(1.5, 0.04)];
        cases.push(("soot-outside-tube", v.clone(), 1., 0));
        v.flows.push(flow(0., 0.15));
        cases.push(("soot-outside-tube-with-second-jet", v, 1., 0));
        let mut v = base.clone();
        v.intensity = 0.;
        cases.push(("intensity-zero-still-absorbs", v, 1., 0));
        let mut v = base.clone();
        v.tint[3] = 0.;
        cases.push(("zero-opacity", v, 1., 0));
        let mut v = base.clone();
        v.optics.extinction = 0.;
        cases.push(("zero-extinction", v, 1., 0));
        let mut v = base.clone();
        v.optics.density = 0.;
        cases.push(("zero-density", v, 1., 0));
        cases.push(("fully-opaque-depth-occluded", base.clone(), 0.05, 0));
        cases.push(("partially-depth-truncated", base.clone(), 0.3, 0));
        cases.push(("zero-mask", base.clone(), 1., 1));
        let mut v = base.clone();
        v.occluders = vec![VolumeOccluderDraw {
            center: [0., 0., 0.5],
            profile: (0..43)
                .map(|i| [-0.8 + i as f64 * 1.6 / 42., 0.12])
                .collect(),
            feather: 0.01,
        }];
        cases.push(("radial-occluder-profile", v, 1., 0));
        cases.push(("mask-one-byte-below-cutoff", base.clone(), 1., 2));
        cases.push(("mask-two-bytes-above-cutoff", base.clone(), 1., 3));
        cases.push(("mask-cutoff-bilinear-ramp", base.clone(), 1., 4));
        let mut overlapping = base.clone();
        overlapping.occluders = vec![
            VolumeOccluderDraw {
                center: [-0.03, 0., 0.5],
                profile: (0..43)
                    .map(|i| [-0.8 + i as f64 * 1.6 / 42., 0.12])
                    .collect(),
                feather: 0.04,
            },
            VolumeOccluderDraw {
                center: [0.03, 0., 0.5],
                profile: (0..43)
                    .map(|i| [-0.8 + i as f64 * 1.6 / 42., 0.12])
                    .collect(),
                feather: 0.04,
            },
        ];
        cases.push(("overlapping-43-point-occluders", overlapping, 1., 0));
        let mut curved = flow(0., 0.1);
        curved.nodes.clear();
        let mut arc = 0.;
        let mut previous: Option<[f64; 3]> = None;
        for i in 0..=24 {
            let u = i as f64 / 24.;
            let p = [
                -0.7 + 1.4 * u,
                0.1 * (u * std::f64::consts::PI * 1.5).sin(),
                0.45 + 0.05 * (u * std::f64::consts::TAU).cos(),
            ];
            if let Some(a) = previous {
                arc +=
                    ((p[0] - a[0]).powi(2) + (p[1] - a[1]).powi(2) + (p[2] - a[2]).powi(2)).sqrt();
            }
            curved.nodes.push(VolumeFlowNode {
                position: p,
                radius: 0.05 + u * 0.05,
                travel: arc,
                arc,
                speed: 1.,
            });
            previous = Some(p);
        }
        curved.reversed = true;
        let mut v = base.clone();
        v.chamber.radius = 0.45;
        v.chamber.fill = 0.3;
        v.flows = vec![curved];
        v.smoke = 1.;
        v.optics.soot = 0.7;
        v.ignition = Some(ignition());
        cases.push(("curved-24-segment-smoke-ignition", v, 1., 0));
        let empty = EffectFrame {
            fire: vec![],
            fluid: vec![],
            volumes: vec![],
            particles: vec![],
            surfaces: vec![],
        };
        let plain = renderer
            .prepare_managed(
                &[EffectRenderInput {
                    instance_id: 1,
                    frame: &empty,
                    resources: &white,
                }],
                managed_camera(),
            )
            .unwrap();
        let backgrounds = [[0., 0., 0., 0.], [0.1, 0.2, 0.6, 0.7]];
        let mut clear_images = Vec::new();
        for background in backgrounds {
            clear_images.push(capture(&domain, &renderer, &plain, None, 1., background).await);
        }
        let mut active_frames = 0usize;
        let mut reference = None;
        let mut compared = 0;
        let mut soot_saved = None;
        let mut no_flow_saved = None;
        for (name, case, depth, mask_index) in cases {
            let mut affected_for_case = 0usize;
            for phase in [0., 1.37, 4.22, 7.99] {
                let mut volume = case.clone();
                volume.phase_seconds = phase;
                volume.validate().unwrap();
                let frame = EffectFrame {
                    fire: vec![],
                    fluid: vec![],
                    volumes: vec![volume],
                    particles: vec![],
                    surfaces: vec![],
                };
                let prepared = prepare_test_volume(
                    &domain,
                    &mut renderer,
                    &frame,
                    match mask_index {
                        0 => &white,
                        1 => &black,
                        2 => &low,
                        3 => &high,
                        4 => &ramp,
                        _ => unreachable!(),
                    },
                )
                .await;
                if reference.is_none() {
                    let support = prepared
                        .managed
                        .as_ref()
                        .unwrap()
                        .volume_support
                        .as_ref()
                        .unwrap();
                    reference = Some(pipeline_for_source(
                        domain.device(),
                        &support.uniform_layout,
                        &support.depth_layout,
                        ORIGINAL,
                    ));
                }
                for (background_index, background) in backgrounds.into_iter().enumerate() {
                    let actual =
                        capture(&domain, &renderer, &prepared, None, depth, background).await;
                    let original = capture(
                        &domain,
                        &renderer,
                        &prepared,
                        reference.as_ref(),
                        depth,
                        background,
                    )
                    .await;
                    same_pixels(
                        &format!("{name}/phase={phase}/bg={background:?}"),
                        &actual,
                        &original,
                    );
                    compared += 1;
                    let affected = actual
                        .chunks_exact(8)
                        .zip(clear_images[background_index].chunks_exact(8))
                        .filter(|(a, b)| a != b)
                        .count();
                    affected_for_case += affected;
                    active_frames += usize::from(affected > 0);
                    if matches!(
                        name,
                        "no-density"
                            | "zero-opacity"
                            | "zero-extinction"
                            | "zero-density"
                            | "fully-opaque-depth-occluded"
                            | "zero-mask"
                            | "mask-one-byte-below-cutoff"
                    ) {
                        same_pixels(
                            &format!("{name} must be exact identity composition"),
                            &actual,
                            &clear_images[background_index],
                        );
                    }

                    if phase == 0. && background[3] > 0. {
                        if name == "chamber-only" {
                            no_flow_saved = Some(actual.clone());
                        }
                        if name == "soot-outside-tube" {
                            soot_saved = Some(actual.clone());
                        }
                        if name == "intensity-zero-still-absorbs" {
                            let clear = &clear_images[background_index];
                            assert_ne!(
                                &actual, clear,
                                "zero intensity is black absorption, not an empty volume"
                            );
                        }
                    }
                }
            }
            if !matches!(
                name,
                "no-density"
                    | "zero-opacity"
                    | "zero-extinction"
                    | "zero-density"
                    | "fully-opaque-depth-occluded"
                    | "zero-mask"
                    | "mask-one-byte-below-cutoff"
            ) {
                assert!(
                    affected_for_case > 0,
                    "{name}: fixture must draw visible contribution, not only compare backgrounds"
                );
            }
            eprintln!(
                "VOLUME_PARITY_CASE name={name} changed_pixels_over_samples={affected_for_case}"
            );
        }
        assert_ne!(
            soot_saved.unwrap(),
            no_flow_saved.unwrap(),
            "far-field soot fixture must affect visible chamber pixels"
        );
        let validation = scope.pop().await;
        assert!(validation.is_none(), "GPU validation: {validation:?}");
        eprintln!(
            "VOLUME_ORIGINAL_PIXEL_PARITY comparisons={compared} active_frames={active_frames} extent={WIDTH}x{WIDTH} ray_steps=72 exact_rgba16f=true"
        );
    });
}
