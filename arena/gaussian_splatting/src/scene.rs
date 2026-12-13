//! Immutable demonstration sources and transient presentation state, outside Project authoring.
use crate::{
    data::{Gaussian, GaussianCloud, LoadLimits},
    mesh::MeshFixture,
    splat::{SplatRenderer, SplatSettings, covariance},
};
use cell_3d::projection::WorldBounds;
use cell_graphics::paint_image::ExternalImageId;
use eui_winit::UiGpuFrame;
use math::{Vec2, core::Affine3d};
use render::three_d::*;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OccluderPlacement {
    #[default]
    Hidden,
    Front,
    Middle,
    Back,
}
#[derive(Clone, Copy, Debug)]
pub struct LabSettings {
    pub splats: bool,
    pub meshes: bool,
    pub mip_filter: bool,
    pub opacity: f32,
    pub scale: f32,
    pub occluder: OccluderPlacement,
}
impl Default for LabSettings {
    fn default() -> Self {
        Self {
            splats: true,
            meshes: true,
            mip_filter: true,
            opacity: 1.,
            scale: 1.,
            occluder: OccluderPlacement::Hidden,
        }
    }
}
#[derive(Default, Clone, Copy, Debug)]
pub struct LabMetrics {
    pub point_count: usize,
    pub gpu_bytes: u64,
    pub sort_ms: f64,
    pub sort_upload_bytes: u64,
    pub mesh_draw_calls: u32,
}
struct GpuScene {
    device: Arc<wgpu::Device>,
    meshes: MeshFixture,
    renderer: StaticSceneRenderer,
    view: StaticSceneView,
    splats: SplatRenderer,
    last_mesh: Option<(bool, Option<Affine3d>)>,
}
struct ModelCandidate {
    label: String,
    world: Vec<Gaussian>,
    bounds: WorldBounds,
}
pub struct LabScene {
    pub orbit: OrbitCamera,
    pub settings: LabSettings,
    label: String,
    world: Vec<Gaussian>,
    bounds: WorldBounds,
    metrics: LabMetrics,
    gpu: Option<GpuScene>,
    fit_requested: bool,
    pending_model: Option<ModelCandidate>,
    model_result: Option<Result<String, String>>,
}
impl LabScene {
    /// Validates and normalizes a read-only source. Device admission happens on the first encode;
    /// startup errors propagate explicitly because there is no previously accepted GPU model yet.
    pub fn new(cloud: GaussianCloud, label: String) -> Result<Self, String> {
        let (world, bounds) = present_cloud(cloud)?;
        let metrics = LabMetrics {
            point_count: world.len(),
            ..Default::default()
        };
        Ok(Self {
            orbit: initial_orbit(),
            settings: LabSettings::default(),
            label,
            world,
            bounds,
            metrics,
            gpu: None,
            fit_requested: true,
            pending_model: None,
            model_result: None,
        })
    }
    /// Queues a fully checked CPU candidate. The accepted model, label, camera and GPU resources
    /// remain unchanged until the current device has admitted its replacement.
    pub fn set_cloud(&mut self, cloud: GaussianCloud, label: String) -> Result<(), String> {
        if self.pending_model.is_some() {
            return Err("已有模型正在等待设备准备".into());
        }
        let (world, bounds) = present_cloud(cloud)?;
        self.pending_model = Some(ModelCandidate {
            label,
            world,
            bounds,
        });
        Ok(())
    }
    pub fn has_pending_model(&self) -> bool {
        self.pending_model.is_some()
    }
    /// A load outcome is separate from a frame-rendering error. A rejected replacement can be
    /// reported while the old model continues rendering successfully.
    pub fn take_model_result(&mut self) -> Option<Result<String, String>> {
        self.model_result.take()
    }
    pub fn label(&self) -> &str {
        &self.label
    }
    pub fn metrics(&self) -> &LabMetrics {
        &self.metrics
    }
    pub fn fit(&mut self) {
        self.fit_requested = true;
    }
    pub fn bounds(&self) -> WorldBounds {
        self.bounds
    }

    pub fn encode(
        &mut self,
        frame: &mut UiGpuFrame<'_>,
        image: ExternalImageId,
        size: Vec2,
    ) -> Result<(), String> {
        if size.x <= 0. || size.y <= 0. {
            return Ok(());
        }
        let device = frame.context.shared_device();
        if let Some(candidate) = self.pending_model.take() {
            match SplatRenderer::new(frame.context, &candidate.world) {
                Ok(splats) => {
                    if let Some(gpu) = self
                        .gpu
                        .as_mut()
                        .filter(|g| Arc::ptr_eq(&g.device, &device))
                    {
                        // Keep mesh caches, the shared color/depth view, and the existing target.
                        gpu.splats = splats;
                    } else {
                        self.gpu = Some(GpuScene::new(frame.context, splats));
                    }
                    self.label = candidate.label;
                    self.world = candidate.world;
                    self.bounds = candidate.bounds;
                    self.orbit = initial_orbit();
                    self.fit_requested = true;
                    self.model_result = Some(Ok(self.label.clone()));
                }
                Err(error) => self.model_result = Some(Err(error)),
            }
        }
        if self
            .gpu
            .as_ref()
            .is_none_or(|g| !Arc::ptr_eq(&g.device, &device))
        {
            let splats = SplatRenderer::new(frame.context, &self.world)?;
            self.gpu = Some(GpuScene::new(frame.context, splats));
            if self.model_result.is_none() {
                self.model_result = Some(Ok(self.label.clone()));
            }
        }
        if self.fit_requested {
            self.orbit
                .fit(Some(self.bounds), size)
                .map_err(|e| e.to_string())?;
            self.orbit.zoom(80.).map_err(|e| e.to_string())?;
            self.fit_requested = false;
        }
        let camera = self.orbit.camera(size).map_err(|e| e.to_string())?;
        let width = (size.x * frame.scale_factor).ceil().clamp(1., 3072.) as u32;
        let height = (size.y * frame.scale_factor).ceil().clamp(1., 3072.) as u32;
        let target = match frame.images.get(image) {
            Some(target) if target.size() == (width, height) => target.clone(),
            _ => frame
                .images
                .create_target(image, width, height, wgpu::TextureFormat::Rgba8UnormSrgb)
                .map_err(|e| e.to_string())?,
        };
        let occluder = self.occluder_world();
        let Some(gpu) = self.gpu.as_mut() else {
            return Err("GPU 场景尚未初始化".into());
        };
        let mesh_key = (self.settings.meshes, occluder);
        if gpu.last_mesh != Some(mesh_key) {
            let projection = if self.settings.meshes {
                gpu.meshes.projection(occluder)
            } else {
                Default::default()
            };
            gpu.renderer
                .update(&projection, &gpu.meshes)
                .map_err(|e| e.to_string())?;
            gpu.last_mesh = Some(mesh_key);
        }
        let settings = SplatSettings {
            mip_filter: self.settings.mip_filter,
            opacity: self.settings.opacity,
            scale: self.settings.scale,
        };
        let prepared = if self.settings.splats {
            Some(gpu.splats.prepare(camera, (width, height), settings)?)
        } else {
            None
        };
        // A neutral background makes the trained model colors and opaque depth boundary legible.
        gpu.renderer
            .encode_with_linear_overlay(
                &mut gpu.view,
                frame.encoder,
                render::three_d::StaticSceneFrame {
                    target: &target,
                    camera,
                    clear: [0.032, 0.038, 0.052, 1.],
                },
                None,
                |pass| {
                    if let Some(prepared) = &prepared {
                        gpu.splats.draw(pass, prepared);
                    }
                },
            )
            .map_err(|e| e.to_string())?;
        self.metrics = LabMetrics {
            point_count: self.world.len(),
            gpu_bytes: gpu.splats.stats.gpu_bytes,
            sort_ms: gpu.splats.stats.sort_ms,
            sort_upload_bytes: if prepared.is_some() {
                gpu.splats.stats.sort_upload_bytes
            } else {
                0
            },
            mesh_draw_calls: gpu.view.stats().draw_calls as u32,
        };
        Ok(())
    }
    fn occluder_world(&self) -> Option<Affine3d> {
        let distance = match self.settings.occluder {
            OccluderPlacement::Hidden => return None,
            OccluderPlacement::Front => 1.55,
            OccluderPlacement::Middle => 0.,
            OccluderPlacement::Back => -1.55,
        };
        let basis = self.orbit.basis();
        // The test plate tracks the camera basis so front/intersect/back retain their meaning
        // during navigation. This fixture transform is a transient presentation experiment.
        let center = std::array::from_fn(|i| {
            (self.bounds.min[i] + self.bounds.max[i]) * 0.5 + basis.back[i] * distance
        });
        Some(Affine3d::from_columns([
            basis.right.map(|v| v * 0.22),
            basis.up.map(|v| v * 0.95),
            basis.back.map(|v| v * 0.04),
            center,
        ]))
    }
}

impl GpuScene {
    fn new(context: &render::RenderContext<'_>, splats: SplatRenderer) -> Self {
        let renderer = StaticSceneRenderer::new(context, StaticSceneLimits::default());
        let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
        view.set_shading(ShadingSettings {
            mode: ShadingMode::MaterialPreview,
            exposure: 1.,
            tone_mapping: false,
        });
        Self {
            device: context.shared_device(),
            meshes: MeshFixture::new(),
            renderer,
            view,
            splats,
            last_mesh: None,
        }
    }
}

fn initial_orbit() -> OrbitCamera {
    let mut orbit = OrbitCamera::default();
    // Reference Materials camera: source Z-up (0,-4,2), mapped to Cell's Y-up.
    let _ = orbit.rotate(Vec2::new(std::f32::consts::FRAC_PI_4 / 0.008, 8.));
    orbit
}

/// Presentation-only normalization. Center-dominated models preserve the original display
/// transform. Coincident centers and scale-dominated sources instead use 3-sigma support bounds.
fn present_cloud(cloud: GaussianCloud) -> Result<(Vec<Gaussian>, WorldBounds), String> {
    if cloud.gaussians.is_empty() || cloud.gaussians.len() > LoadLimits::default().max_points {
        return Err("模型的 Gaussian 数量超出预览预算".into());
    }
    if !(0..3).all(|i| {
        cloud.bounds_min[i].is_finite()
            && cloud.bounds_max[i].is_finite()
            && cloud.bounds_min[i] <= cloud.bounds_max[i]
    }) {
        return Err("模型包围范围非法".into());
    }
    let mut actual_min = [f32::INFINITY; 3];
    let mut actual_max = [f32::NEG_INFINITY; 3];
    let mut max_scale = 0_f64;
    for g in &cloud.gaussians {
        let norm: f64 = g.rotation.iter().map(|v| f64::from(*v).powi(2)).sum();
        if !g
            .position
            .iter()
            .chain(g.scale.iter())
            .chain(g.rotation.iter())
            .chain(g.color.iter())
            .all(|v| v.is_finite())
            || g.scale.iter().any(|v| *v <= 0.)
            || g.color.iter().any(|v| !(0. ..=1.).contains(v))
            || !norm.is_finite()
            || (norm - 1.).abs() > 1e-3
        {
            return Err("模型包含非法 Gaussian 参数".into());
        }
        for i in 0..3 {
            actual_min[i] = actual_min[i].min(g.position[i]);
            actual_max[i] = actual_max[i].max(g.position[i]);
            max_scale = max_scale.max(f64::from(g.scale[i]));
        }
    }
    if actual_min != cloud.bounds_min || actual_max != cloud.bounds_max {
        return Err("模型包围范围与 Gaussian 中心不一致".into());
    }
    let center: [f64; 3] = std::array::from_fn(|i| {
        (f64::from(cloud.bounds_min[i]) + f64::from(cloud.bounds_max[i])) * 0.5
    });
    let center_span = (0..3)
        .map(|i| f64::from(cloud.bounds_max[i]) - f64::from(cloud.bounds_min[i]))
        .fold(0_f64, f64::max);
    let support_span = 6. * max_scale;
    let use_support = support_span >= center_span;
    let span = center_span.max(support_span);
    let factor = (2.6 / span) as f32;
    if !factor.is_finite() || factor <= 0. {
        return Err("模型尺寸无法在预览精度内表示".into());
    }
    let h = std::f32::consts::FRAC_1_SQRT_2;
    let mut world: Vec<_> = cloud
        .gaussians
        .into_iter()
        .map(|mut g| {
            let p: [f32; 3] = std::array::from_fn(|i| {
                ((f64::from(g.position[i]) - center[i]) * f64::from(factor)) as f32
            });
            g.position = [p[0], p[2], -p[1]];
            g.scale = g.scale.map(|v| v * factor);
            let [x, y, z, w] = g.rotation;
            g.rotation = [h * (x - w), h * (y + z), h * (z - y), h * (w + x)];
            g
        })
        .collect();
    let mut bounds = WorldBounds {
        min: [f64::INFINITY; 3],
        max: [f64::NEG_INFINITY; 3],
    };
    for g in &world {
        let covariance = covariance(g);
        if !g
            .position
            .iter()
            .chain(g.scale.iter())
            .chain(covariance.iter())
            .all(|v| v.is_finite())
            || g.scale.iter().any(|v| *v <= 0.)
        {
            return Err("归一后的 Gaussian 超出预览精度".into());
        }
        let radius = if use_support {
            [covariance[0], covariance[3], covariance[5]].map(|v| 3. * f64::from(v.max(0.)).sqrt())
        } else {
            [0.; 3]
        };
        for (i, radius) in radius.into_iter().enumerate() {
            bounds.min[i] = bounds.min[i].min(f64::from(g.position[i]) - radius);
            bounds.max[i] = bounds.max[i].max(f64::from(g.position[i]) + radius);
        }
    }
    if !(0..3).all(|i| bounds.min[i].is_finite() && bounds.max[i].is_finite())
        || !(0..3).any(|i| bounds.max[i] > bounds.min[i])
    {
        return Err("模型没有可取景的有限范围".into());
    }
    // Preserve the accepted reference placement exactly; support-dominated sources stand on
    // their lower 3-sigma surface rather than placing their centers directly on the plinth.
    let base = bounds.min[1] as f32;
    let offset = -0.31 - base;
    for g in &mut world {
        g.position[1] += offset;
    }
    if use_support {
        bounds.min[1] += f64::from(offset);
        bounds.max[1] += f64::from(offset);
    } else {
        // Bounds follow the final f32 centers, matching the original reference-model path.
        bounds.min[1] = world
            .iter()
            .map(|g| f64::from(g.position[1]))
            .fold(f64::INFINITY, f64::min);
        bounds.max[1] = world
            .iter()
            .map(|g| f64::from(g.position[1]))
            .fold(f64::NEG_INFINITY, f64::max);
    }
    Ok((world, bounds))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::SourceFormat;

    fn coincident(count: usize, scale: f32) -> GaussianCloud {
        GaussianCloud {
            gaussians: vec![
                Gaussian {
                    position: [0.; 3],
                    scale: [scale; 3],
                    rotation: [0., 0., 0., 1.],
                    color: [1., 0., 0., 1.],
                };
                count
            ],
            bounds_min: [0.; 3],
            bounds_max: [0.; 3],
            source_format: SourceFormat::Splat,
        }
    }

    #[test]
    fn single_and_coincident_gaussians_fit_their_finite_support() {
        for count in [1, 4] {
            for scale in [1., 1e30, f32::MAX] {
                let scene = LabScene::new(coincident(count, scale), "support".into()).unwrap();
                assert!((scene.bounds.min[1] + 0.31).abs() < 1e-5);
                for axis in 0..3 {
                    let width = scene.bounds.max[axis] - scene.bounds.min[axis];
                    assert!(width.is_finite() && (2.59..2.61).contains(&width));
                }
                assert!(scene.world.iter().all(|g| {
                    g.scale.iter().all(|v| *v > 0. && *v < 0.44)
                        && covariance(g).iter().all(|v| v.is_finite())
                }));
                let mut orbit = scene.orbit;
                orbit
                    .fit(Some(scene.bounds), Vec2::new(800., 600.))
                    .unwrap();
                assert!(orbit.distance() > 1.);
                orbit.camera(Vec2::new(800., 600.)).unwrap();
            }
        }
    }

    #[test]
    fn center_dominated_cloud_keeps_existing_display_coordinates() {
        let mut cloud = coincident(2, 0.02);
        cloud.gaussians[0].position = [-2., -1., -0.25];
        cloud.gaussians[1].position = [2., 1., 0.25];
        cloud.bounds_min = cloud.gaussians[0].position;
        cloud.bounds_max = cloud.gaussians[1].position;
        let (world, bounds) = present_cloud(cloud).unwrap();
        for (g, expected) in world.iter().zip([[-1.3, -0.31, 0.65], [1.3, 0.015, -0.65]]) {
            assert!(
                g.position
                    .iter()
                    .zip(expected)
                    .all(|(a, b)| (*a - b).abs() < 1e-6)
            );
            assert!(g.scale.iter().all(|v| (*v - 0.013).abs() < 1e-6));
        }
        assert_eq!(bounds.min[1], f64::from(world[0].position[1]));
        assert_eq!(bounds.max[1], f64::from(world[1].position[1]));
    }

    #[test]
    fn malformed_candidates_do_not_replace_or_queue_over_the_accepted_model() {
        let mut scene = LabScene::new(coincident(1, 0.1), "accepted".into()).unwrap();
        let world = scene.world.as_ptr();
        let bounds = scene.bounds;
        let orbit = scene.orbit;
        for problem in 0..6 {
            let mut candidate = coincident(1, 0.1);
            match problem {
                0 => candidate.bounds_max[0] = 1.,
                1 => candidate.gaussians[0].position[0] = f32::NAN,
                2 => candidate.gaussians[0].scale[0] = 0.,
                3 => candidate.gaussians[0].rotation[3] = 0.,
                4 => candidate.gaussians[0].color[0] = 2.,
                _ => candidate.gaussians.clear(),
            }
            assert!(scene.set_cloud(candidate, "invalid".into()).is_err());
            assert_eq!(scene.label(), "accepted");
            assert_eq!(scene.world.as_ptr(), world);
            assert_eq!(scene.bounds, bounds);
            assert_eq!(scene.orbit, orbit);
            assert!(!scene.has_pending_model());
            assert!(scene.take_model_result().is_none());
        }
        scene
            .set_cloud(coincident(2, 0.1), "candidate".into())
            .unwrap();
        assert!(scene.has_pending_model());
        assert_eq!(scene.label(), "accepted");
        assert_eq!(scene.world.as_ptr(), world);
        assert_eq!(scene.metrics().point_count, 1);
        assert!(scene.take_model_result().is_none());
        assert!(
            scene
                .set_cloud(coincident(1, 0.1), "racing".into())
                .is_err()
        );
        assert_eq!(scene.pending_model.as_ref().unwrap().label, "candidate");
    }
}
