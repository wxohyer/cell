//! Foreground raster coordinator on the existing EUI DeviceResources domain.
//! Worker data and GPU publication have separate lifetimes; no device or IO here.
use crate::{raster_source::RasterPreview, tracer::TraceSettings};
use eui_winit::UiGpuFrame;
use render::{core::resource_budget::ConsumerKind, three_d::*};
use std::sync::Arc;

pub(crate) struct RasterHost {
    // Views/resources drop before source owners. Child payloads are independently
    // registered too, so renderer caches and frame consumers may outlive this host.
    renderer: StaticSceneRenderer,
    view: StaticSceneView,
    domain: Arc<render::core::device_resources::DeviceResources>,
    source: Option<Arc<RasterPreview>>,
    pending: Option<Arc<RasterPreview>>,
    base: Option<Arc<RasterPreview>>,
    material_generation: u64,
}
impl RasterHost {
    pub fn new(frame: &mut UiGpuFrame<'_>) -> Result<Option<Self>, String> {
        let domain = frame.context.device_resources().clone();
        let consumer = domain
            .budget()
            .register_consumer(ConsumerKind::Other, Default::default())
            .map_err(|e| e.to_string())?;
        let Some(renderer) = StaticSceneRenderer::with_consumer_and_frame_budget(
            frame.context,
            Default::default(),
            consumer,
            frame.resources,
        )
        .map_err(|e| e.to_string())?
        else {
            return Ok(None);
        };
        let mut view =
            StaticSceneView::try_new(&renderer, Default::default()).map_err(|e| e.to_string())?;
        view.set_shading(ShadingSettings {
            mode: ShadingMode::Scene,
            exposure: 1.,
            tone_mapping: true,
        });
        view.set_directional_shadows(Some(DirectionalShadowSettings::default()))
            .map_err(|e| e.to_string())?;
        Ok(Some(Self {
            renderer,
            view,
            domain,
            source: None,
            pending: None,
            base: None,
            material_generation: 0,
        }))
    }
    pub fn belongs_to(
        &self,
        domain: &Arc<render::core::device_resources::DeviceResources>,
    ) -> bool {
        Arc::ptr_eq(&self.domain, domain)
    }
    pub fn pending(&self) -> bool {
        self.pending.is_some() || self.renderer.streamed_status().pending
    }
    pub fn set_source(
        &mut self,
        base: Arc<RasterPreview>,
        generation: u64,
        updates: &[(usize, f32, f32)],
    ) -> Result<(), String> {
        if self
            .base
            .as_ref()
            .is_some_and(|old| Arc::ptr_eq(old, &base))
            && self.material_generation == generation
        {
            return Ok(());
        }
        let source = if updates.is_empty() {
            base.clone()
        } else {
            base.with_material_factors(updates, crate::cpu_budget::host_cpu_budget())?
        };
        self.renderer
            .begin_streamed_models(source.projections(), source.source())
            .map_err(|e| e.to_string())?;
        self.base = Some(base);
        self.material_generation = generation;
        self.pending = Some(source);
        Ok(())
    }
    pub fn set_effective_source(&mut self, source: Arc<RasterPreview>) -> Result<(), String> {
        if self
            .pending
            .as_ref()
            .or(self.source.as_ref())
            .is_some_and(|old| Arc::ptr_eq(old, &source))
        {
            return Ok(());
        }
        self.renderer
            .begin_streamed_models(source.projections(), source.source())
            .map_err(|e| e.to_string())?;
        self.base = None;
        self.pending = Some(source);
        Ok(())
    }
    /// Returns false on a shared-frame deferral. The Host pumps uploads once
    /// after all view producers; a pending source retains the previous full image.
    pub fn encode(
        &mut self,
        frame: &mut UiGpuFrame<'_>,
        target: &Arc<render::ui::external_image::ExternalImageTarget>,
        camera: render::pathtrace::CameraSnapshot,
        settings: TraceSettings,
        exposure: f32,
        display_profile: cell_3d::render_recipe::RecipeDisplayProfile,
    ) -> Result<bool, String> {
        if self.renderer.streamed_status().pending {
            let cap = frame.resources.cpu_prepare_remaining();
            let minimum = StaticSceneRenderer::minimum_cpu_prepare_bytes();
            if frame.resources.limits().cpu_prepare_bytes > 0
                && frame.resources.limits().cpu_prepare_bytes < minimum
            {
                return Err("光栅 CPU 帧额度不足以准备一个顶点".into());
            }
            let report = self
                .renderer
                .prepare_streamed_uploads(if cap >= minimum { cap } else { 0 })
                .map_err(|e| e.to_string())?;
            frame
                .resources
                .report_cpu_prepared(report.cpu_packed_bytes)
                .map_err(|e| e.to_string())?;
            self.renderer
                .finish_streamed_uploads_with_budget(frame.resources)
                .map_err(|e| e.to_string())?;
            if self.renderer.streamed_status().pending {
                return Ok(false);
            }
        }
        let source = self
            .pending
            .as_ref()
            .or(self.source.as_ref())
            .ok_or("光栅没有已准备来源")?;
        let (intensity, rotation) = source.environment_parameters();
        if !self
            .renderer
            .set_environment_image_with_budget(
                &mut self.view,
                Some((
                    source.environment(),
                    StudioEnvironment {
                        intensity: intensity * settings.environment_intensity,
                        rotation_radians: rotation + settings.environment_rotation,
                        background: settings.background_mode == 0,
                    },
                )),
                frame.resources,
            )
            .map_err(|e| e.to_string())?
        {
            return Ok(false);
        }
        self.view.set_preview_lights(Some(source.lights()));
        self.view.set_shading(ShadingSettings {
            mode: ShadingMode::Scene,
            exposure: render::display::exposure_gain(exposure)?,
            tone_mapping: true,
        });
        let background = match settings.background_mode {
            0 => None,
            1 => Some(PreviewBackground::Opaque([1.; 3])),
            2 => Some(PreviewBackground::Opaque([0.18; 3])),
            3 => Some(PreviewBackground::Opaque([0.; 3])),
            4 => Some(PreviewBackground::Transparent),
            _ => return Err("光栅背景模式无效".into()),
        };
        self.view
            .set_preview_display(PreviewDisplay {
                content_size: Some(camera.output_size()),
                grounded_environment: settings.grounded_background,
                background,
                display_profile,
            })
            .map_err(|e| e.to_string())?;
        let upload = self
            .renderer
            .estimated_dynamic_upload_bytes(&self.view, None, None)
            .map_err(|e| e.to_string())?;
        if upload > frame.resources.limits().upload_bytes {
            return Err(format!("光栅绘制需要{upload}字节，超过整帧上传额度"));
        }
        if upload > frame.resources.upload_remaining() {
            return Ok(false);
        }
        frame
            .resources
            .reserve_dynamic_upload(upload)
            .map_err(|e| e.to_string())?;
        target.pin_frame(frame.pins).map_err(|e| e.to_string())?;
        self.renderer
            .encode(
                &mut self.view,
                frame.encoder,
                target,
                camera.raster_camera(),
                [0.; 4],
            )
            .map_err(|e| e.to_string())?;
        self.renderer
            .pin_frame(frame.pins)
            .map_err(|e| e.to_string())?;
        self.view.pin_frame(frame.pins).map_err(|e| e.to_string())?;
        if let Some(source) = self.pending.take() {
            self.source = Some(source);
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_3d::render_recipe::{StagePreset, StudioPreset};
    use render::{
        RenderContext, UiMeshRenderer,
        core::{
            frame_resources::{FrameResourceBudget, FrameResourceLimits},
            upload_scheduler::UploadScheduler,
        },
    };
    fn wait(ctx: &RenderContext<'_>) {
        ctx.device()
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(10)),
            })
            .unwrap();
    }
    fn render_case(ctx: &RenderContext<'_>, options: crate::stage::StageOptions) -> Vec<u8> {
        let budget = crate::cpu_budget::CpuBudget::new(128 * 1024 * 1024);
        let base = crate::samples::material_spheres();
        let show_whole_stage = options.stage != crate::stage::StageKind::None;
        let scene =
            crate::stage::compose_with_budget(&base, options, true, &budget, &|| false).unwrap();
        let prepared = crate::prepare::prepare(&scene).unwrap();
        let source =
            crate::raster_source::prepare(&scene, base.meshes.len(), None, &budget, &|| false)
                .unwrap();
        let mut pose = prepared.default_camera();
        if show_whole_stage {
            let bounds = prepared.bounds();
            let center = std::array::from_fn::<_, 3, _>(|i| (bounds[0][i] + bounds[1][i]) * 0.5);
            let extent = (0..3)
                .map(|i| bounds[1][i] - bounds[0][i])
                .fold(0f32, f32::max)
                .max(1.);
            pose.target = center;
            pose.position = [
                center[0] + extent * 0.65,
                center[1] + extent * 0.65,
                center[2] + extent * 1.6,
            ];
        }
        let camera = render::pathtrace::CameraSnapshot::new(
            pose,
            prepared.origin(),
            prepared.bounds(),
            (64, 64),
        )
        .unwrap();
        let mut ui = UiMeshRenderer::new_with_format(ctx, wgpu::TextureFormat::Rgba8UnormSrgb);
        let target = ui
            .external_images_mut()
            .create_target_candidate(64, 64, wgpu::TextureFormat::Rgba8UnormSrgb)
            .unwrap();
        let uploads = UploadScheduler::shared(ctx.device_resources()).unwrap();
        let mut host = None;
        let mut ready = false;
        for _ in 0..100 {
            uploads.collect_completed();
            let mut encoder = ctx.device().create_command_encoder(&Default::default());
            let mut pins = ctx.device_resources().new_frame().unwrap();
            let mut resources = FrameResourceBudget::new(FrameResourceLimits::default());
            {
                let mut frame = UiGpuFrame {
                    context: ctx,
                    encoder: &mut encoder,
                    pins: &mut pins,
                    images: ui.external_images_mut(),
                    resources: &mut resources,
                    logical_size: math::Vec2::new(64., 64.),
                    physical_size: (64, 64),
                    scale_factor: 1.,
                };
                if host.is_none() {
                    host = RasterHost::new(&mut frame).unwrap();
                }
                let host = host.as_mut().unwrap();
                host.set_effective_source(source.clone()).unwrap();
                ready = host
                    .encode(
                        &mut frame,
                        &target,
                        camera,
                        TraceSettings {
                            background_mode: 4,
                            ..Default::default()
                        },
                        0.,
                        cell_3d::render_recipe::RecipeDisplayProfile::NarkowiczFit,
                    )
                    .unwrap();
            }
            let cap = resources.begin_upload_pump().unwrap();
            let report = uploads.pump(cap).unwrap();
            resources
                .finish_upload_pump(
                    report.staging_bytes,
                    report.payload_bytes,
                    report.blocked.is_some(),
                )
                .unwrap();
            ctx.device_resources()
                .submit_tracked(encoder.finish(), pins)
                .unwrap();
            wait(ctx);
            if ready {
                break;
            }
        }
        assert!(
            ready,
            "streamed raster did not finish within 100 Host frames"
        );
        // Exhaust the shared dynamic allowance after an accepted full image.
        // The coordinator defers before encoding any new target content.
        let mut encoder = ctx.device().create_command_encoder(&Default::default());
        let mut pins = ctx.device_resources().new_frame().unwrap();
        let mut exhausted = FrameResourceBudget::new(FrameResourceLimits::default());
        exhausted
            .reserve_dynamic_upload(exhausted.limits().upload_bytes)
            .unwrap();
        let mut frame = UiGpuFrame {
            context: ctx,
            encoder: &mut encoder,
            pins: &mut pins,
            images: ui.external_images_mut(),
            resources: &mut exhausted,
            logical_size: math::Vec2::new(64., 64.),
            physical_size: (64, 64),
            scale_factor: 1.,
        };
        assert!(
            !host
                .as_mut()
                .unwrap()
                .encode(
                    &mut frame,
                    &target,
                    camera,
                    TraceSettings {
                        background_mode: 4,
                        ..Default::default()
                    },
                    0.,
                    cell_3d::render_recipe::RecipeDisplayProfile::NarkowiczFit,
                )
                .unwrap()
        );
        drop(encoder);
        drop(pins);
        let buffer = ctx.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("Native raster acceptance readback"),
            size: 64 * 256,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = ctx.device().create_command_encoder(&Default::default());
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
                    rows_per_image: Some(64),
                },
            },
            wgpu::Extent3d {
                width: 64,
                height: 64,
                depth_or_array_layers: 1,
            },
        );
        let mut pins = ctx.device_resources().new_frame().unwrap();
        target.pin_frame(&mut pins).unwrap();
        ctx.device_resources()
            .submit_tracked(encoder.finish(), pins)
            .unwrap();
        let (send, recv) = std::sync::mpsc::channel();
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                send.send(result).unwrap();
            });
        wait(ctx);
        recv.recv().unwrap().unwrap();
        let pixels = buffer.slice(..).get_mapped_range().unwrap().to_vec();
        buffer.unmap();
        assert!(
            pixels
                .chunks_exact(4)
                .any(|p| p[3] > 0 && p[..3].iter().any(|v| *v > 5))
        );
        pixels
    }
    #[test]
    #[ignore = "actual Native GPU acceptance, explicitly run after the CPU suite"]
    fn native_raster_eight_stages_and_eight_rigs_share_host_device_without_surface() {
        let ctx = pollster::block_on(async {
            let instance = Arc::new(wgpu::Instance::new(
                wgpu::InstanceDescriptor::new_without_display_handle(),
            ));
            let adapter = instance.request_adapter(&Default::default()).await.unwrap();
            eprintln!("Native raster adapter: {:?}", adapter.get_info());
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
        let validation = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
        let output = std::env::temp_dir().join(format!(
            "cell-raytrace-raster-acceptance-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&output).unwrap();
        eprintln!("Native raster artifacts: {}", output.display());
        let mut images = Vec::new();
        for &stage in StagePreset::ALL {
            let pixels = render_case(
                &ctx,
                crate::stage::StageOptions {
                    stage: crate::stage::StageKind::Preset(stage),
                    lighting: crate::stage::LightingPreset::Preset(StudioPreset::Softbox),
                    ..Default::default()
                },
            );
            image::save_buffer(
                output.join(format!("stage-{}.png", stage.key())),
                &pixels,
                64,
                64,
                image::ColorType::Rgba8,
            )
            .unwrap();
            images.push(pixels);
        }
        for &rig in StudioPreset::ALL {
            let pixels = render_case(
                &ctx,
                crate::stage::StageOptions {
                    lighting: crate::stage::LightingPreset::Preset(rig),
                    ..Default::default()
                },
            );
            image::save_buffer(
                output.join(format!("rig-{}.png", rig.key())),
                &pixels,
                64,
                64,
                image::ColorType::Rgba8,
            )
            .unwrap();
            images.push(pixels);
        }
        assert_eq!(images.len(), 16);
        // The eight rigs use the same camera and object geometry. Stage cameras
        // cover each full set's bounds, so pixel differences alone are not a
        // geometry-equivalence proof for those eight cases.
        assert_eq!(
            images[8..]
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            8,
            "all eight light rigs must produce distinct visible outputs with the same camera"
        );
        assert!(pollster::block_on(validation.pop()).is_none());
    }
}
