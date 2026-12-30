//! Graph camera with legal pan bounds, separated `raw_pan` / damped `render_pan`,
//! asymptotic overscroll rubber-banding (with optional ±1-2% micro-scale stretch),
//! velocity-inheriting critically damped spring bounce-back, macOS trackpad `ScrollPhase`
//! momentum handling, and Edge Auto-Pan when dragging nodes near viewport edges.

use cell_graphics::GraphCameraUniform;
use math::{Rect, Vec2};
use serde::{Deserialize, Serialize};

/// Default critically damped spring angular frequency (rad/s) for boundary bounce-back.
pub const BOUNCE_SPRING_OMEGA: f32 = 16.0;
/// Position stop threshold for spring bounce-back (`< 0.5px` snaps cleanly to zero).
pub const CAMERA_BOUNCE_STOP_PX: f32 = 0.5;
/// Velocity stop threshold for spring bounce-back (`< 2.0px/s` snaps cleanly to zero).
pub const CAMERA_BOUNCE_STOP_VEL: f32 = 2.0;
/// Maximum micro-stretch amplitude (±1.8%) when dragging past the legal pan boundary.
pub const CAMERA_MICRO_STRETCH_MAX: f32 = 0.018;

/// Subtle edge-anchored stretch transform when overscrolled past legal pan bounds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CanvasStretchTransform {
    pub pivot: Vec2,
    pub scale: Vec2,
}

impl CanvasStretchTransform {
    pub const IDENTITY: Self = Self {
        pivot: Vec2::ZERO,
        scale: Vec2::new(1.0, 1.0),
    };

    #[inline]
    pub fn is_identity(&self) -> bool {
        (self.scale.x - 1.0).abs() <= 1.0e-6 && (self.scale.y - 1.0).abs() <= 1.0e-6
    }
}

#[inline]
fn clamp_pan(pan: Vec2, pan_bounds: Option<(Vec2, Vec2)>) -> Vec2 {
    let Some((min_pan, max_pan)) = pan_bounds else {
        return pan;
    };
    Vec2::new(
        pan.x.clamp(min_pan.x, max_pan.x),
        pan.y.clamp(min_pan.y, max_pan.y),
    )
}

fn step_critically_damped_axis_with_thresholds(
    pos: &mut f32,
    velocity: &mut f32,
    target: f32,
    omega: f32,
    stop_epsilon: f32,
    stop_velocity: f32,
    dt: f32,
) -> bool {
    let x = *pos - target;
    let vel = *velocity;
    if x.abs() <= stop_epsilon && vel.abs() <= stop_velocity {
        *pos = target;
        *velocity = 0.0;
        return false;
    }
    let exp = (-omega * dt).exp();
    let next_x = (x + (vel + omega * x) * dt) * exp;
    let next_v = (vel - omega * (vel + omega * x) * dt) * exp;
    if next_x.abs() <= stop_epsilon && next_v.abs() <= stop_velocity {
        *pos = target;
        *velocity = 0.0;
        return true;
    }
    *pos = target + next_x;
    *velocity = next_v;
    true
}

/// Platform scroll gesture phase (aligned with macOS trackpad `NSEventPhase` / momentum).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ScrollPhase {
    #[default]
    Discrete,
    MayBegin,
    Began,
    Changed,
    Ended,
    Momentum,
    Cancelled,
}

/// Configuration for camera zoom limits, boundary padding, rubber-banding, and edge auto-pan.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GraphCameraConfig {
    pub min_zoom: f32,
    pub max_zoom: f32,
    /// Padding around the content bounding box in world units.
    pub content_padding_world: f32,
    /// Characteristic stiffness distance for asymptotic rubber-band damping (screen px).
    pub rubber_band_stiffness_px: f32,
    /// Maximum allowed rendered overscroll per axis (screen px).
    pub max_overscroll_px: f32,
    /// Critically damped spring angular frequency `omega` (rad/s, default `16.0`).
    pub bounce_spring_omega: f32,
    /// Enables subtle ±1-2% micro-scale stretch during boundary overscroll.
    pub micro_stretch_enabled: bool,
    /// Maximum micro-scale stretch amplitude (`0.0..=0.04`, default `0.018`).
    pub micro_stretch_max: f32,
    /// Edge auto-pan activation band thickness in logical px from viewport border.
    pub edge_auto_pan_margin_px: f32,
    /// Maximum edge auto-pan speed in logical px/s.
    pub edge_auto_pan_max_speed_px: f32,
}

impl Default for GraphCameraConfig {
    fn default() -> Self {
        Self {
            min_zoom: 0.12,
            max_zoom: 4.0,
            content_padding_world: 220.0,
            rubber_band_stiffness_px: 96.0,
            max_overscroll_px: 140.0,
            bounce_spring_omega: BOUNCE_SPRING_OMEGA,
            micro_stretch_enabled: true,
            micro_stretch_max: CAMERA_MICRO_STRETCH_MAX,
            edge_auto_pan_margin_px: 48.0,
            edge_auto_pan_max_speed_px: 520.0,
        }
    }
}

/// Graph canvas camera state separating unconstrained `raw_pan` from damped `render_pan`.
#[derive(Clone, Copy, Debug)]
pub struct GraphCamera {
    /// Unconstrained target pan (screen-space translation of world origin).
    pub raw_pan: Vec2,
    /// Damped pan actually used for rendering & hit-testing.
    pub render_pan: Vec2,
    /// Current zoom factor (`1.0` = 100%).
    pub zoom: f32,
    /// Current pan velocity in logical px/s (inherited by spring bounce-back on release).
    pub pan_velocity: Vec2,
    /// Whether the user is actively dragging or holding a trackpad gesture.
    pub gesture_active: bool,
    /// Whether OS momentum scrolling (e.g. macOS trackpad inertia) is currently active.
    pub os_momentum_active: bool,
    /// Subtle ±1-2% micro-stretch transform when pulled past the boundary.
    pub stretch: CanvasStretchTransform,
    /// Configuration knobs.
    pub config: GraphCameraConfig,
}

impl Default for GraphCamera {
    fn default() -> Self {
        Self::new(GraphCameraConfig::default())
    }
}

impl GraphCamera {
    pub fn new(config: GraphCameraConfig) -> Self {
        Self {
            raw_pan: Vec2::ZERO,
            render_pan: Vec2::ZERO,
            zoom: 1.0,
            pan_velocity: Vec2::ZERO,
            gesture_active: false,
            os_momentum_active: false,
            stretch: CanvasStretchTransform::IDENTITY,
            config,
        }
    }

    /// World-space top-left origin currently at screen `(0, 0)`.
    #[inline]
    pub fn view_origin_world(&self) -> Vec2 {
        -self.render_pan / self.zoom.max(1.0e-4)
    }

    /// Transforms a world point to viewport-local screen logical pixels.
    #[inline]
    pub fn world_to_screen(&self, world: Vec2) -> Vec2 {
        let base = world * self.zoom + self.render_pan;
        if self.stretch.is_identity() {
            base
        } else {
            Vec2::new(
                (base.x - self.stretch.pivot.x) * self.stretch.scale.x + self.stretch.pivot.x,
                (base.y - self.stretch.pivot.y) * self.stretch.scale.y + self.stretch.pivot.y,
            )
        }
    }

    /// Transforms a viewport-local screen logical pixel point to world space.
    #[inline]
    pub fn screen_to_world(&self, screen: Vec2) -> Vec2 {
        let unstretched = if self.stretch.is_identity() {
            screen
        } else {
            Vec2::new(
                (screen.x - self.stretch.pivot.x) / self.stretch.scale.x.max(1.0e-4)
                    + self.stretch.pivot.x,
                (screen.y - self.stretch.pivot.y) / self.stretch.scale.y.max(1.0e-4)
                    + self.stretch.pivot.y,
            )
        };
        (unstretched - self.render_pan) / self.zoom.max(1.0e-4)
    }

    /// Visible rectangle in world coordinates (with optional safety margin in world units).
    #[inline]
    pub fn visible_world_rect(&self, viewport_size: Vec2, margin_world: f32) -> Rect {
        let min = self.screen_to_world(Vec2::ZERO) - Vec2::splat(margin_world);
        let max = self.screen_to_world(viewport_size) + Vec2::splat(margin_world);
        Rect::from_min_max(min, max)
    }

    /// Computes legal pan bounds `[min_pan, max_pan]` from the content bounding box + padding.
    /// Small graphs stay inside the viewport; large graphs can pan smoothly from edge to edge.
    pub fn compute_pan_bounds(
        &self,
        viewport_size: Vec2,
        content_bounds_world: Option<Rect>,
    ) -> Option<(Vec2, Vec2)> {
        let content = content_bounds_world?;
        if viewport_size.x <= 1.0 || viewport_size.y <= 1.0 {
            return None;
        }
        let pad = self.config.content_padding_world;
        let padded = Rect::from_min_max(
            content.min - Vec2::splat(pad),
            content.max + Vec2::splat(pad),
        );
        let zoom = self.zoom.max(1.0e-4);

        let axis = |vp: f32, world_min: f32, world_max: f32| -> (f32, f32) {
            let a = -world_min * zoom;
            let b = vp - world_max * zoom;
            (a.min(b), a.max(b))
        };
        let (min_x, max_x) = axis(viewport_size.x, padded.min.x, padded.max.x);
        let (min_y, max_y) = axis(viewport_size.y, padded.min.y, padded.max.y);
        Some((Vec2::new(min_x, min_y), Vec2::new(max_x, max_y)))
    }

    /// Asymptotic rubber-band mapping from unconstrained `raw_pan` to damped `render_pan`.
    fn map_asymptotic_axis(raw: f32, min_b: f32, max_b: f32, stiffness: f32, max_over: f32) -> f32 {
        if raw >= min_b && raw <= max_b {
            return raw;
        }
        let (edge, over) = if raw > max_b {
            (max_b, raw - max_b)
        } else {
            (min_b, raw - min_b)
        };
        let sign = over.signum();
        let abs_over = over.abs();
        let s = stiffness.max(1.0);
        // Smooth asymptotic curve: `max_over * (1 - 1 / (1 + abs_over / s))`
        let damped = max_over * (abs_over / (abs_over + s));
        edge + sign * damped
    }

    fn update_render_pan_and_stretch(
        &mut self,
        viewport_size: Vec2,
        bounds: Option<(Vec2, Vec2)>,
    ) {
        if let Some((min_b, max_b)) = bounds {
            self.render_pan = Vec2::new(
                Self::map_asymptotic_axis(
                    self.raw_pan.x,
                    min_b.x,
                    max_b.x,
                    self.config.rubber_band_stiffness_px,
                    self.config.max_overscroll_px,
                ),
                Self::map_asymptotic_axis(
                    self.raw_pan.y,
                    min_b.y,
                    max_b.y,
                    self.config.rubber_band_stiffness_px,
                    self.config.max_overscroll_px,
                ),
            );
            let over = self.render_pan - clamp_pan(self.render_pan, Some((min_b, max_b)));
            if self.config.micro_stretch_enabled && over.length() > CAMERA_BOUNCE_STOP_PX {
                let axis_scale = |o: f32, edge: f32| -> (f32, f32) {
                    if o.abs() <= CAMERA_BOUNCE_STOP_PX {
                        return (0.0, 1.0);
                    }
                    let frac = (o.abs() / self.config.max_overscroll_px.max(1.0)).clamp(0.0, 1.0);
                    let pivot = if o > 0.0 { 0.0 } else { edge };
                    (pivot, 1.0 + self.config.micro_stretch_max.clamp(0.0, 0.05) * frac)
                };
                let (px, sx) = axis_scale(over.x, viewport_size.x);
                let (py, sy) = axis_scale(over.y, viewport_size.y);
                self.stretch = CanvasStretchTransform {
                    pivot: Vec2::new(px, py),
                    scale: Vec2::new(sx, sy),
                };
            } else {
                self.stretch = CanvasStretchTransform::IDENTITY;
            }
        } else {
            self.render_pan = self.raw_pan;
            self.stretch = CanvasStretchTransform::IDENTITY;
        }
    }

    /// Starts an interactive pan drag gesture.
    pub fn begin_pan_drag(&mut self) {
        self.gesture_active = true;
        self.os_momentum_active = false;
        self.pan_velocity = Vec2::ZERO;
    }

    /// Applies an interactive pan delta (screen logical px) while tracking instantaneous velocity.
    pub fn apply_pan_drag(
        &mut self,
        delta_px: Vec2,
        dt: f32,
        viewport_size: Vec2,
        bounds: Option<(Vec2, Vec2)>,
    ) {
        self.gesture_active = true;
        self.raw_pan += delta_px;
        let prev_render = self.render_pan;
        self.update_render_pan_and_stretch(viewport_size, bounds);
        if dt > 1.0e-4 {
            let inst_vel = (self.render_pan - prev_render) / dt;
            // Exponential smoothing for clean release velocity inheritance.
            self.pan_velocity = self.pan_velocity * 0.65 + inst_vel * 0.35;
        }
    }

    /// Ends an interactive pan drag gesture; spring bounce-back inherits `pan_velocity`.
    pub fn end_pan_drag(&mut self) {
        self.gesture_active = false;
        self.raw_pan = self.render_pan;
    }

    /// Handles trackpad / mouse-wheel scroll deltas with explicit macOS `ScrollPhase` support.
    pub fn handle_scroll(
        &mut self,
        delta_px: Vec2,
        phase: ScrollPhase,
        dt: f32,
        viewport_size: Vec2,
        bounds: Option<(Vec2, Vec2)>,
    ) {
        match phase {
            ScrollPhase::MayBegin | ScrollPhase::Began => {
                self.gesture_active = true;
                self.os_momentum_active = false;
                self.raw_pan = self.render_pan;
            }
            ScrollPhase::Changed => {
                self.gesture_active = true;
                self.os_momentum_active = false;
                self.apply_pan_drag(delta_px, dt, viewport_size, bounds);
            }
            ScrollPhase::Ended | ScrollPhase::Cancelled => {
                self.gesture_active = false;
                self.os_momentum_active = false;
                self.raw_pan = self.render_pan;
            }
            ScrollPhase::Momentum => {
                self.gesture_active = false;
                self.os_momentum_active = true;
                // Damp momentum aggressively if already overscrolled so spring wins smoothly.
                let overscrolled = bounds.is_some_and(|b| {
                    let c = clamp_pan(self.render_pan, Some(b));
                    (self.render_pan - c).length() > 1.0
                });
                let damp = if overscrolled { 0.25 } else { 1.0 };
                self.raw_pan += delta_px * damp;
                let prev = self.render_pan;
                self.update_render_pan_and_stretch(viewport_size, bounds);
                if dt > 1.0e-4 {
                    self.pan_velocity = (self.render_pan - prev) / dt;
                }
            }
            ScrollPhase::Discrete => {
                self.gesture_active = false;
                self.os_momentum_active = false;
                self.raw_pan += delta_px;
                self.update_render_pan_and_stretch(viewport_size, bounds);
                self.raw_pan = self.render_pan;
            }
        }
    }

    /// Zooms smoothly around a focal point in viewport-local logical pixels.
    pub fn zoom_around(&mut self, factor: f32, anchor_screen: Vec2) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let world_before = self.screen_to_world(anchor_screen);
        let next_zoom = (self.zoom * factor).clamp(self.config.min_zoom, self.config.max_zoom);
        if (next_zoom - self.zoom).abs() <= 1.0e-6 {
            return;
        }
        self.zoom = next_zoom;
        let next_pan = anchor_screen - world_before * next_zoom;
        self.raw_pan = next_pan;
        self.render_pan = next_pan;
    }

    /// Computes Edge Auto-Pan velocity & shifts camera when dragging a node near viewport borders.
    /// Returns the world-space delta applied to the camera (so dragged node stays under pointer).
    pub fn step_edge_auto_pan(
        &mut self,
        pointer_screen: Vec2,
        viewport_size: Vec2,
        dt: f32,
        bounds: Option<(Vec2, Vec2)>,
    ) -> Vec2 {
        let dt = dt.clamp(0.0, 0.05);
        if dt <= 0.0 || viewport_size.x <= 1.0 || viewport_size.y <= 1.0 {
            return Vec2::ZERO;
        }
        let margin = self.config.edge_auto_pan_margin_px.max(1.0);
        let max_speed = self.config.edge_auto_pan_max_speed_px;
        let axis_speed = |coord: f32, extent: f32| -> f32 {
            if coord < margin {
                let t = ((margin - coord) / margin).clamp(0.0, 1.0);
                t * t * max_speed
            } else if coord > extent - margin {
                let t = ((coord - (extent - margin)) / margin).clamp(0.0, 1.0);
                -t * t * max_speed
            } else {
                0.0
            }
        };
        let speed = Vec2::new(
            axis_speed(pointer_screen.x, viewport_size.x),
            axis_speed(pointer_screen.y, viewport_size.y),
        );
        if speed.length_squared() <= 1.0e-4 {
            return Vec2::ZERO;
        }
        let delta_px = speed * dt;
        let prev = self.render_pan;
        self.raw_pan += delta_px;
        if let Some(b) = bounds {
            self.raw_pan = clamp_pan(self.raw_pan, Some(b));
        }
        self.render_pan = self.raw_pan;
        self.stretch = CanvasStretchTransform::IDENTITY;
        let applied_px = self.render_pan - prev;
        -applied_px / self.zoom.max(1.0e-4)
    }

    /// Steps critically damped spring bounce-back when released outside legal bounds.
    /// Returns `true` if still animating (caller should request another frame);
    /// returns `false` once `< 0.5px` and `< 2.0px/s`, snapping cleanly to target and stopping redraws.
    pub fn step_bounce_back(
        &mut self,
        dt: f32,
        viewport_size: Vec2,
        bounds: Option<(Vec2, Vec2)>,
    ) -> bool {
        if self.gesture_active {
            return false;
        }
        let Some((min_b, max_b)) = bounds else {
            self.stretch = CanvasStretchTransform::IDENTITY;
            return false;
        };
        let target = clamp_pan(self.render_pan, Some((min_b, max_b)));
        let over = self.render_pan - target;
        if over.length() <= CAMERA_BOUNCE_STOP_PX && self.pan_velocity.length() <= CAMERA_BOUNCE_STOP_VEL {
            self.render_pan = target;
            self.raw_pan = target;
            self.pan_velocity = Vec2::ZERO;
            self.os_momentum_active = false;
            self.stretch = CanvasStretchTransform::IDENTITY;
            return false;
        }
        let dt = dt.clamp(0.0, 0.05);
        if dt <= 0.0 {
            return true;
        }

        let omega = self.config.bounce_spring_omega.clamp(4.0, 40.0);
        let moved_x = step_critically_damped_axis_with_thresholds(
            &mut self.render_pan.x,
            &mut self.pan_velocity.x,
            target.x,
            omega,
            CAMERA_BOUNCE_STOP_PX,
            CAMERA_BOUNCE_STOP_VEL,
            dt,
        );
        let moved_y = step_critically_damped_axis_with_thresholds(
            &mut self.render_pan.y,
            &mut self.pan_velocity.y,
            target.y,
            omega,
            CAMERA_BOUNCE_STOP_PX,
            CAMERA_BOUNCE_STOP_VEL,
            dt,
        );
        self.raw_pan = self.render_pan;

        let remaining = (self.render_pan - target).length();
        let speed = self.pan_velocity.length();
        if remaining <= CAMERA_BOUNCE_STOP_PX && speed <= CAMERA_BOUNCE_STOP_VEL {
            self.render_pan = target;
            self.raw_pan = target;
            self.pan_velocity = Vec2::ZERO;
            self.os_momentum_active = false;
            self.stretch = CanvasStretchTransform::IDENTITY;
            return false;
        }

        if self.config.micro_stretch_enabled {
            let cur_over = self.render_pan - target;
            let frac_x = (cur_over.x.abs() / self.config.max_overscroll_px.max(1.0)).clamp(0.0, 1.0);
            let frac_y = (cur_over.y.abs() / self.config.max_overscroll_px.max(1.0)).clamp(0.0, 1.0);
            self.stretch = CanvasStretchTransform {
                pivot: Vec2::new(
                    if cur_over.x > 0.0 { 0.0 } else { viewport_size.x },
                    if cur_over.y > 0.0 { 0.0 } else { viewport_size.y },
                ),
                scale: Vec2::new(
                    1.0 + CAMERA_MICRO_STRETCH_MAX * frac_x,
                    1.0 + CAMERA_MICRO_STRETCH_MAX * frac_y,
                ),
            };
        }
        moved_x || moved_y
    }

    /// Exports the current camera state as a 48B GPU [`GraphCameraUniform`].
    pub fn to_gpu_uniform(&self, viewport_size: Vec2, dpr: f32) -> GraphCameraUniform {
        let origin = self.view_origin_world();
        GraphCameraUniform {
            viewport: [
                viewport_size.x.max(1.0),
                viewport_size.y.max(1.0),
                dpr.max(1.0),
                self.zoom.max(1.0e-4),
            ],
            pan_origin: [origin.x, origin.y, self.stretch.pivot.x, self.stretch.pivot.y],
            stretch_flags: [self.stretch.scale.x, self.stretch.scale.y, 0.0, 0.0],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rubber_band_separates_raw_and_render_pan_and_bounds_stretch() {
        let mut cam = GraphCamera::default();
        let vp = Vec2::new(1000.0, 600.0);
        let content = Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(400.0, 300.0));
        let bounds = cam.compute_pan_bounds(vp, Some(content));

        cam.begin_pan_drag();
        cam.apply_pan_drag(Vec2::new(1200.0, 0.0), 1.0 / 60.0, vp, bounds);
        assert!(cam.raw_pan.x > cam.render_pan.x, "render_pan must be damped");
        assert!(
            cam.stretch.scale.x > 1.0 && cam.stretch.scale.x <= 1.0 + CAMERA_MICRO_STRETCH_MAX + 1e-5,
            "micro-stretch must stay within ±1-2% range, got {}",
            cam.stretch.scale.x
        );
    }

    #[test]
    fn critically_damped_bounce_back_converges_and_stops_redraw() {
        let mut cam = GraphCamera::default();
        let vp = Vec2::new(1000.0, 600.0);
        let content = Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(800.0, 500.0));
        let bounds = cam.compute_pan_bounds(vp, Some(content));

        cam.begin_pan_drag();
        cam.apply_pan_drag(Vec2::new(900.0, -400.0), 1.0 / 60.0, vp, bounds);
        cam.end_pan_drag();

        let mut steps = 0;
        let mut active = true;
        while active && steps < 240 {
            active = cam.step_bounce_back(1.0 / 60.0, vp, bounds);
            steps += 1;
        }
        assert!(!active, "bounce-back must converge and stop redrawing");
        assert!(steps < 120, "should settle promptly within ~2s, took {steps} frames");
        assert_eq!(cam.pan_velocity, Vec2::ZERO);
        assert!(cam.stretch.is_identity());
    }

    #[test]
    fn edge_auto_pan_activates_near_border_and_returns_world_delta() {
        let mut cam = GraphCamera::default();
        let vp = Vec2::new(1000.0, 600.0);
        let center_delta = cam.step_edge_auto_pan(Vec2::new(500.0, 300.0), vp, 1.0 / 60.0, None);
        assert_eq!(center_delta, Vec2::ZERO);

        let right_edge_delta = cam.step_edge_auto_pan(Vec2::new(990.0, 300.0), vp, 1.0 / 60.0, None);
        assert!(right_edge_delta.x > 0.0, "dragging near right edge pans world right");
    }
}
