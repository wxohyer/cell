//! Per-view camera work. Only the previous presentation drives the next candidate.
//! Solver allocation, step count, lighting, collision and particle inputs are independent.
use super::{
    FireRayBudget, Layer, QualityProfile, RenderContext, STEPS_PER_PRESENT, SceneFireRenderer,
    StaticCamera,
};
use crate::{
    DeviceResources,
    core::resource_budget::{ConsumerLease, FramePins},
};
use cell_3d::{asset::LocalId, document::SceneComponentId, effects::FireDraw};
use cell_fire::library::fire_simulation::SimulationBackend;
use cell_fire::library::scene_volume_renderer::joint::{JointCameraStats, JointMedium};
use math::core::{Affine3d, Mat4, Vec4};
use std::sync::Arc;

mod gpu;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FireViewOptions {
    pub lod: bool,
    pub temporal: bool,
    /// Projected domain samples per frame for the joint camera only.
    /// None (or lod=false) preserves the original fixed resolution policy.
    pub joint_sample_target: Option<u64>,
    /// Optional target ceiling, still subject to the device and consumer budgets.
    pub max_history_bytes: u64,
}

impl Default for FireViewOptions {
    fn default() -> Self {
        Self {
            lod: true,
            temporal: true,
            joint_sample_target: None,
            max_history_bytes: 128 << 20,
        }
    }
}

impl FireViewOptions {
    /// Editor viewports can reduce only joint camera work under high load.
    /// Fixed-output captures and unconfigured Player views keep Default.
    pub fn interactive() -> Self {
        Self {
            joint_sample_target: Some(96_000_000),
            ..Self::default()
        }
    }
}

#[derive(Clone, Debug)]
pub struct FireLayerStats {
    pub instance: u64,
    pub system: LocalId,
    pub simulation_step: u32,
    /// Tier and distance cap, before the optional joint-camera budget.
    pub lod_ray_limit: u32,
    /// Actual cap encoded for this medium, not a count of GPU samples.
    pub ray_limit: u32,
    pub projected_pixels: f32,
    pub lod: u8,
    pub active_bricks: u64,
    pub grid_limited: bool,
}

#[derive(Clone, Debug)]
pub struct FireViewStats {
    pub size: [u32; 2],
    pub requested: QualityProfile,
    pub effective: QualityProfile,
    pub layers: Vec<FireLayerStats>,
    pub joint: Option<JointCameraStats>,
    pub scattering_orders: u32,
    /// Zero if disabled, unsupported or denied by budget.
    pub history_bytes: u64,
    /// Estimated solver, volume, transport, joint, mixed particle and temporal storage.
    /// Excludes view-wide optics, geometry, shadow maps and driver overhead.
    pub estimated_bytes: u64,
    /// None means reprojection was permitted. Individual pixels may still reject history.
    pub history_reset: Option<&'static str>,
}

struct Binding {
    resources: Arc<DeviceResources>,
    consumer: ConsumerLease,
    options: FireViewOptions,
    camera: Option<SceneComponentId>,
    seek: u64,
}

struct Record {
    draw: FireDraw,
    target: u32,
    budget: FireRayBudget,
    visible: bool,
}

struct Frame {
    optics: [u32; 2],
    camera: StaticCamera,
    id: Option<SceneComponentId>,
    seek: u64,
    stats: FireViewStats,
    records: Vec<Record>,
}

impl Frame {
    fn index(&self, layer: &Layer) -> Option<usize> {
        self.stats
            .layers
            .iter()
            .zip(&self.records)
            .position(|(s, r)| {
                s.instance == layer.instance
                    && s.system == layer.draw.system
                    && r.draw.definition.same_emitter_set(&layer.draw.definition)
            })
    }

    fn find(&self, layer: &Layer) -> Option<(&Record, &FireLayerStats)> {
        let i = self.index(layer)?;
        Some((&self.records[i], &self.stats.layers[i]))
    }

    fn continuity(&self, previous: &Self) -> Option<&'static str> {
        if self.stats.size != previous.stats.size {
            return Some("resize");
        }
        if self.id != previous.id || cut(self.camera, previous.camera) {
            return Some("camera_cut");
        }
        if self.seek != previous.seek {
            return Some("seek");
        }
        if (self.stats.requested, self.stats.effective)
            != (previous.stats.requested, previous.stats.effective)
        {
            return Some("quality");
        }
        if self.optics != previous.optics {
            return Some("optics");
        }
        if self.records.len() != previous.records.len() {
            return Some("topology");
        }
        let mut moving = self.camera != previous.camera;
        for (r, s) in self.records.iter().zip(&self.stats.layers) {
            let Some((last, old)) =
                previous
                    .records
                    .iter()
                    .zip(&previous.stats.layers)
                    .find(|(record, old)| {
                        old.system == s.system
                            && old.instance == s.instance
                            && record.draw.definition.same_emitter_set(&r.draw.definition)
                    })
            else {
                return Some("topology");
            };
            if r.draw.definition != last.draw.definition
                || r.draw.path_sampler != last.draw.path_sampler
                || r.draw.seed != last.draw.seed
                || r.draw.tint != last.draw.tint
                || r.visible != last.visible
            {
                return Some("field_change");
            }
            if r.draw.cycle != last.draw.cycle
                || r.target < last.target
                || r.target - last.target > STEPS_PER_PRESENT
                || s.simulation_step < old.simulation_step
                || s.simulation_step - old.simulation_step > STEPS_PER_PRESENT
                || r.target.abs_diff(s.simulation_step) > STEPS_PER_PRESENT
                || last.target.abs_diff(old.simulation_step) > STEPS_PER_PRESENT
            {
                return Some("replay_or_jump");
            }
            moving |= s.simulation_step != old.simulation_step
                || r.draw.local_to_world != last.draw.local_to_world;
        }
        // Re-rendering an identical frozen sample should never converge towards another image.
        (!moving).then_some("stationary")
    }
}

fn cut(a: StaticCamera, b: StaticCamera) -> bool {
    let perspective = |c: StaticCamera| c.view_projection[..3].iter().any(|axis| axis[3] != 0.);
    let alignment: f64 = a.forward.iter().zip(b.forward).map(|(x, y)| x * y).sum();
    let shift: f64 = a
        .origin
        .iter()
        .zip(b.origin)
        .map(|(x, y)| (x - y).powi(2))
        .sum();
    let projection_change = (0..2).any(|row| {
        let norm = |c: StaticCamera| {
            c.view_projection[..3]
                .iter()
                .map(|v| v[row].powi(2))
                .sum::<f32>()
        };
        let (x, y) = (norm(a), norm(b));
        x.min(y) < x.max(y) * 0.6
    });
    perspective(a) != perspective(b) || alignment < 0.93 || shift > 64. || projection_change
}

fn matrix(columns: [[f32; 4]; 4]) -> Mat4 {
    let [a, b, c, d] = columns.map(Vec4::from);
    Mat4::from_cols(a, b, c, d)
}

fn local_clip(camera: StaticCamera, draw: &FireDraw) -> Option<Mat4> {
    let anchor = Affine3d::from_columns(draw.local_to_world.map(|[x, y, z, _]| [x, y, z]));
    let world = matrix(anchor.relative_columns_f32(camera.origin)?);
    let result = matrix(camera.view_projection).mul_mat4(&world);
    result.is_finite().then_some(result)
}

// Conservative projected area of current active brick boxes, without GPU readback.
// A near-plane intersection can fill the screen. Offscreen fields remain simulated.
fn coverage(layer: &Layer, camera: StaticCamera, size: [u32; 2]) -> (f32, f32) {
    let Some(solver) = layer.gpu.solver() else {
        return (0., 0.);
    };
    let full = size[0] as f32 * size[1] as f32;
    let Some(clip) = local_clip(camera, &layer.draw) else {
        return (full, full.sqrt());
    };
    let source = solver.render_source();
    let side = layer.scene.grid().voxel_size * source.brick_cells as f32;
    let mut area = 0_f32;
    let mut closest = f32::INFINITY;
    for b in source.boxes {
        let mut lo = [1_f32; 2];
        let mut hi = [-1_f32; 2];
        let mut behind = 0;
        let mut outside = [true; 6];
        for bits in 0..8 {
            let p: [f32; 3] = std::array::from_fn(|i| {
                (if bits & (1 << i) == 0 {
                    b.min[i] as f32
                } else {
                    b.max[i] as f32 + 1.
                }) * side
            });
            let c = clip.mul_vec4(Vec4::new(p[0], p[1], p[2], 1.));
            for (flag, distance) in
                outside
                    .iter_mut()
                    .zip([c.w + c.x, c.w - c.x, c.w + c.y, c.w - c.y, c.z, c.w - c.z])
            {
                *flag &= distance < 0.;
            }
            if c.w <= 0. || c.z < 0. {
                behind += 1;
                continue;
            }
            closest = closest.min(c.w);
            for (i, v) in [c.x / c.w, c.y / c.w].into_iter().enumerate() {
                lo[i] = lo[i].min(v);
                hi[i] = hi[i].max(v);
            }
        }
        if behind == 8 || outside.contains(&true) {
            continue;
        }
        if behind != 0 {
            return (full, full.sqrt());
        }
        area += full * (hi[0] - lo[0]).max(0.) * (hi[1] - lo[1]).max(0.) * 0.25;
    }
    let area = area.min(full);
    // Homogeneous w measures axial distance for perspective; orthographic w remains one.
    (area, area.sqrt() / (closest / 24.).max(1.).sqrt())
}

// Level changes are hysteretic, and the limit moves by at most 1/8 of the tier per presentation.
fn lod(score: f32, previous: Option<(u8, u32)>, cap: u32) -> (u8, u32) {
    let level = match previous.map(|v| v.0) {
        Some(0) if score >= 136. => 0,
        Some(2) if score <= 56. => 2,
        _ if score >= 184. => 0,
        _ if score < 40. => 2,
        _ => 1,
    };
    let desired = cap.div_ceil(1 << level).max(8).min(cap);
    let step = cap.div_ceil(8);
    let limit = previous.map_or(desired, |(_, v)| {
        desired
            .clamp(v.saturating_sub(step), v.saturating_add(step))
            .min(cap)
    });
    (level, limit)
}

#[derive(Default)]
pub(super) struct History {
    pub(super) optics: [u32; 2],
    binding: Option<Binding>,
    gpu: Option<gpu::TemporalGpu>,
    previous: Option<Frame>,
    pending: Option<Frame>,
}

impl SceneFireRenderer {
    /// Abandon stale encoding before any Host early-return path. No clock or history advance.
    pub fn abandon_candidate(&mut self) {
        self.dirty |= std::mem::take(&mut self.encoded);
        self.history.pending = None;
    }

    pub fn configure_history(
        &mut self,
        context: &RenderContext<'_>,
        consumer: &ConsumerLease,
        options: FireViewOptions,
        camera: Option<SceneComponentId>,
        seek: u64,
    ) {
        if self.history.binding.as_ref().is_some_and(|binding| {
            !Arc::ptr_eq(&binding.resources, context.device_resources())
                || binding.consumer.id() != consumer.id()
                || binding.options != options
        }) {
            self.reset_history();
        }
        self.history.binding = Some(Binding {
            resources: context.device_resources().clone(),
            consumer: consumer.clone(),
            options,
            camera,
            seek,
        });
    }

    /// A Host replacing a clock, prewarming, or restoring a checkpoint can invalidate explicitly.
    pub fn reset_history(&mut self) {
        self.history = History::default();
    }

    pub fn pin_history(&self, pins: &mut FramePins) -> Result<(), String> {
        if let Some(gpu) = &self.history.gpu {
            pins.retain_resource(&gpu.lease)
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn presented_stats(&self) -> Option<&FireViewStats> {
        self.history.previous.as_ref().map(|f| &f.stats)
    }
}

impl History {
    pub(super) fn start(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        camera: StaticCamera,
        target: &wgpu::TextureView,
        (requested, effective): (QualityProfile, QualityProfile),
        layers: &[Layer],
    ) -> Option<wgpu::TextureView> {
        let size = [target.texture().width(), target.texture().height()];
        let binding = self.binding.as_ref();
        let options = binding.map_or_else(FireViewOptions::default, |b| b.options);
        let mut frame = Frame {
            optics: self.optics,
            camera,
            id: binding.and_then(|b| b.camera),
            seek: binding.map_or(0, |b| b.seek),
            stats: FireViewStats {
                size,
                requested,
                effective,
                layers: vec![],
                joint: None,
                scattering_orders: 0,
                history_bytes: 0,
                estimated_bytes: 0,
                history_reset: None,
            },
            records: vec![],
        };
        for layer in layers {
            let Some(target) = layer.target().filter(|_| layer.step != 0) else {
                continue;
            };
            let (pixels, score) = coverage(layer, camera, size);
            let mut budget = FireRayBudget::resolve(
                requested,
                effective,
                layer.scene.options().rendering.ray_steps,
            );
            let cap = budget.ray_step_limit.unwrap_or(budget.authored_steps);
            let prev = self.previous.as_ref().filter(|f| {
                f.stats.size == size
                    && f.stats.effective == effective
                    && f.id == frame.id
                    && f.seek == frame.seek
                    && !cut(f.camera, camera)
            });
            let prior = prev.and_then(|f| f.find(layer)).filter(|(r, _)| {
                r.draw.cycle == layer.draw.cycle
                    && r.draw.seed == layer.draw.seed
                    && r.draw.definition == layer.draw.definition
                    && r.draw.path_sampler == layer.draw.path_sampler
            });
            // Never feed the joint reduction back into LOD. In particular a
            // stationary redraw must not progressively lower its own budget.
            let limits = prior.map(|(_, s)| (s.lod, s.lod_ray_limit));
            let (level, limit) = if !options.lod {
                (0, cap)
            } else if prior.is_some_and(|(r, s)| {
                r.draw.local_to_world == layer.draw.local_to_world
                    && s.simulation_step == layer.step
                    && prev.is_some_and(|f| f.camera == camera)
            }) {
                limits.unwrap()
            } else {
                // Bias towards cheaper levels as more simultaneous domains consume the view budget.
                lod(score / (layers.len() as f32).sqrt(), limits, cap)
            };
            if limit < cap {
                budget.ray_step_limit = Some(limit);
            }
            frame.records.push(Record {
                draw: layer.draw.clone(),
                target: target.step,
                budget,
                visible: pixels > 0. && layer.draw.tint[3] > 0.,
            });
            frame.stats.layers.push(FireLayerStats {
                instance: layer.instance,
                system: layer.draw.system.clone(),
                simulation_step: layer.step,
                lod_ray_limit: limit,
                ray_limit: limit,
                projected_pixels: pixels,
                lod: level,
                active_bricks: 0,
                grid_limited: false,
            });
        }
        let reset = match binding {
            _ if !options.temporal => Some("disabled"),
            _ if effective == QualityProfile::Low => Some("low_quality"),
            _ if !frame.records.iter().any(|r| r.visible) => Some("invisible"),
            None => Some("no_host"),
            Some(b) => {
                if self.gpu.as_ref().is_some_and(|g| g.size != size) {
                    self.gpu = None;
                }
                if self.gpu.is_none() {
                    self.gpu = gpu::TemporalGpu::new(b, size);
                }
                if self.gpu.is_none() {
                    Some("budget")
                } else {
                    None
                }
            }
        };
        if reset.is_some() {
            self.gpu = None;
        }
        frame.stats.history_reset = reset.or_else(|| match &self.previous {
            Some(previous)
                if previous.stats.history_bytes > 0
                    && self.gpu.as_ref().is_some_and(|g| g.valid) =>
            {
                frame.continuity(previous)
            }
            _ => Some("cold"),
        });
        let current = self.gpu.as_mut().map(|g| {
            frame.stats.history_bytes = g.lease.info().bytes;
            g.begin(encoder)
        });
        self.pending = Some(frame);
        current
    }

    pub(super) fn budget(&self, layer: &Layer) -> (usize, FireRayBudget) {
        let frame = self.pending.as_ref().expect("prepared fire frame");
        let i = frame.index(layer).expect("prepared fire layer");
        (i, frame.records[i].budget)
    }

    /// Match actual prepared media, not all candidates: empty fields have
    /// no joint slot. The last *presented* frame alone supplies hysteresis.
    pub(super) fn plan_joint(
        &mut self,
        media: &mut [JointMedium],
        slots: &[usize],
    ) -> Result<(), String> {
        if media.is_empty() {
            return Ok(());
        }
        let frame = self.pending.as_mut().expect("prepared fire frame");
        let target = self
            .binding
            .as_ref()
            .filter(|b| b.options.lod)
            .and_then(|b| b.options.joint_sample_target);
        let previous = self
            .previous
            .as_ref()
            .filter(|p| {
                target.is_some() && matches!(frame.continuity(p), None | Some("stationary"))
            })
            .and_then(|p| p.stats.joint)
            .map(|j| j.requested_divisor);
        let mut coverage = [0.; super::MAX_MEDIA];
        for (v, &slot) in coverage.iter_mut().zip(slots) {
            *v = frame.stats.layers[slot].projected_pixels;
        }
        frame.stats.joint = Some(
            JointMedium::plan_camera(
                media,
                frame.stats.size,
                &coverage[..slots.len()],
                target,
                previous,
            )
            .map_err(|e| e.to_string())?,
        );
        for (m, &slot) in media.iter().zip(slots) {
            let s = &mut frame.stats.layers[slot];
            s.ray_limit = m.ray_limit();
            if s.ray_limit < s.lod_ray_limit {
                let budget = &mut frame.records[slot].budget;
                budget.ray_step_limit = Some(s.ray_limit);
                budget.joint_limited = true;
            }
        }
        Ok(())
    }

    pub(super) fn finish(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        hdr: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        layers: &[Layer],
        scattering: bool,
        joint_bytes: u64,
    ) {
        let Some(frame) = &mut self.pending else {
            return;
        };
        if frame.stats.history_reset.is_none()
            && self.previous.as_ref().is_some_and(|p| {
                p.stats.joint.map(|j| j.divisor) != frame.stats.joint.map(|j| j.divisor)
            })
        {
            frame.stats.history_reset = Some("joint_resolution");
        }
        if let Some(gpu) = &mut self.gpu {
            gpu.resolve(encoder, hdr, depth, layers, frame, self.previous.as_ref());
        }
        if scattering {
            frame.stats.scattering_orders = match frame.stats.effective {
                QualityProfile::Low => 1,
                QualityProfile::Balanced => 2,
                QualityProfile::High => 3,
            };
        }
        let mut bytes = frame.stats.history_bytes + joint_bytes;
        // Shared 32^3 x four-domain density and two incident atlases.
        if scattering {
            bytes += 32 * 32 * 32 * 4 * (2 + 8 + 8);
        }
        for l in layers {
            if let Some(stats) = l.gpu.stats(&l.scene) {
                bytes += stats.estimated_memory_bytes;
                if !l.draw.particle_tracks.is_empty() {
                    bytes += cell_fire::engine::sparse_fluid::particle_advection::MAX_GPU_BYTES;
                }
                if let Some(index) = frame.index(l) {
                    let s = &mut frame.stats.layers[index];
                    s.active_bricks =
                        stats.active_voxels / (l.scene.grid().brick_size as u64).pow(3);
                    s.grid_limited = stats.grid_limited;
                }
            }
        }
        frame.stats.estimated_bytes = bytes;
    }

    pub(super) fn presented(&mut self) {
        if let Some(frame) = self.pending.take() {
            if let Some(g) = &mut self.gpu {
                g.presented();
            }
            log::debug!(target:"cell_fire_quality", "presented {:?}", frame.stats);
            self.previous = Some(frame);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fire_joint_budget_is_specific_to_interactive_views() {
        assert_eq!(FireViewOptions::default().joint_sample_target, None);
        let interactive = FireViewOptions::interactive();
        assert!(interactive.lod);
        assert_eq!(interactive.joint_sample_target, Some(96_000_000));
        assert_eq!(
            FireViewOptions {
                joint_sample_target: None,
                ..interactive
            },
            FireViewOptions::default()
        );
    }

    #[test]
    fn fire_lod_hysteresis_is_bounded_and_under_the_effective_cap() {
        assert_eq!(lod(160., Some((0, 128)), 128), (0, 128));
        assert_eq!(lod(160., Some((1, 64)), 128), (1, 64));
        assert_eq!(lod(39., Some((1, 64)), 128), (2, 48));
        assert_eq!(lod(55., Some((2, 32)), 128), (2, 32));
        assert_eq!(lod(0., None, 128), (2, 32));
        assert_eq!(lod(256., Some((2, 32)), 128), (0, 48));
        assert_eq!(lod(0., None, 8), (2, 8));
    }

    fn frame(seek: u64) -> Frame {
        Frame {
            optics: [0; 2],
            camera: StaticCamera {
                view_projection: Mat4::IDENTITY.to_cols_array_2d(),
                origin: [0.; 3],
                forward: [0., 0., -1.],
            },
            id: None,
            seek,
            stats: FireViewStats {
                size: [256; 2],
                requested: QualityProfile::High,
                effective: QualityProfile::High,
                layers: vec![],
                joint: None,
                scattering_orders: 0,
                history_bytes: 1024,
                estimated_bytes: 1024,
                history_reset: None,
            },
            records: vec![],
        }
    }

    #[test]
    fn fire_temporal_rejects_cut_resize_seek_quality_and_stationary_samples() {
        let first = frame(1);
        let mut next = frame(1);
        assert_eq!(next.continuity(&first), Some("stationary"));
        next.camera.origin[0] += 0.01;
        assert_eq!(next.continuity(&first), None);
        next.camera.origin[0] = 9.;
        assert_eq!(next.continuity(&first), Some("camera_cut"));
        next.camera = first.camera;
        next.stats.size[1] += 1;
        assert_eq!(next.continuity(&first), Some("resize"));
        next.stats.size = first.stats.size;
        next.seek += 1;
        assert_eq!(next.continuity(&first), Some("seek"));
        next.seek = first.seek;
        next.optics[1] += 1;
        assert_eq!(next.continuity(&first), Some("optics"));
        next.optics = first.optics;
        next.stats.effective = QualityProfile::Balanced;
        assert_eq!(next.continuity(&first), Some("quality"));
    }

    #[test]
    fn fire_temporal_promotes_only_presented_once_and_drops_stale_candidates() {
        let mut h = History {
            pending: Some(frame(10)),
            ..Default::default()
        };
        h.presented();
        h.pending = Some(frame(11));
        let mut view = SceneFireRenderer {
            history: h,
            encoded: true,
            ..Default::default()
        };
        view.abandon_candidate();
        view.presented();
        assert_eq!(view.history.previous.as_ref().unwrap().seek, 10);
        view.history.pending = Some(frame(12));
        view.encoded = true;
        view.presented();
        view.history.pending = Some(frame(13));
        view.presented();
        assert_eq!(view.history.previous.as_ref().unwrap().seek, 12);
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod profile;
