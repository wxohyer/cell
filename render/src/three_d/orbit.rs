//! Transient editor camera controls. They never edit a Scene author document.
use super::{StaticCamera, StaticRenderError};
use cell_3d::projection::WorldBounds;
use math::{Point3, Vec2, Vec3, core::Mat4};

const MIN_DISTANCE: f64 = 1e-4;
const MAX_DISTANCE: f64 = 1e9;
const FOV: f64 = 50. * std::f64::consts::PI / 180.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OrbitCamera {
    focus: [f64; 3],
    yaw: f64,
    pitch: f64,
    distance: f64,
    scene_radius: f64,
    scene_center: [f64; 3],
}
impl Default for OrbitCamera {
    fn default() -> Self {
        Self {
            focus: [0.; 3],
            yaw: std::f64::consts::FRAC_PI_4,
            pitch: 0.4,
            distance: 5.,
            scene_radius: 1.,
            scene_center: [0.; 3],
        }
    }
}
impl OrbitCamera {
    pub fn focus(&self) -> [f64; 3] {
        self.focus
    }
    pub fn distance(&self) -> f64 {
        self.distance
    }

    /// Fits the bounding sphere inside both field-of-view axes. Oversized or malformed bounds
    /// fail without changing the previous camera. Large origins with small extents remain valid.
    pub fn fit(
        &mut self,
        bounds: Option<WorldBounds>,
        viewport: Vec2,
    ) -> Result<(), StaticRenderError> {
        let aspect = aspect(viewport)?;
        let Some(bounds) = bounds else {
            *self = Self::default();
            return Ok(());
        };
        if !(0..3).all(|i| {
            bounds.min[i].is_finite() && bounds.max[i].is_finite() && bounds.min[i] <= bounds.max[i]
        }) {
            return Err(StaticRenderError::NonFinite);
        }
        let focus = std::array::from_fn(|i| bounds.min[i] * 0.5 + bounds.max[i] * 0.5);
        let extent: [f64; 3] = std::array::from_fn(|i| (bounds.max[i] - bounds.min[i]) * 0.5);
        let radius = extent[0].hypot(extent[1]).hypot(extent[2]).max(1e-4);
        let angle = (FOV * 0.5).min(((FOV * 0.5).tan() * aspect).atan());
        let distance = radius / angle.sin() * 1.15;
        if !distance.is_finite() || distance > MAX_DISTANCE {
            return Err(StaticRenderError::Budget("orbit camera scene extent"));
        }
        self.focus = focus;
        self.distance = distance.max(MIN_DISTANCE);
        self.scene_radius = radius;
        self.scene_center = focus;
        Ok(())
    }
    pub fn rotate(&mut self, delta: Vec2) -> Result<(), StaticRenderError> {
        finite_delta(delta)?;
        self.yaw = (self.yaw - f64::from(delta.x) * 0.008).rem_euclid(std::f64::consts::TAU);
        self.pitch = (self.pitch + f64::from(delta.y) * 0.008).clamp(-1.55, 1.55);
        Ok(())
    }
    pub fn zoom(&mut self, logical_delta: f32) -> Result<(), StaticRenderError> {
        if !logical_delta.is_finite() {
            return Err(StaticRenderError::NonFinite);
        }
        let factor = (-f64::from(logical_delta).clamp(-1000., 1000.) * 0.002).exp();
        self.distance = (self.distance * factor).clamp(MIN_DISTANCE, MAX_DISTANCE);
        Ok(())
    }
    pub fn pan(&mut self, delta: Vec2, viewport: Vec2) -> Result<(), StaticRenderError> {
        finite_delta(delta)?;
        aspect(viewport)?;
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        let right = [cy, 0., -sy];
        let up = [-sy * sp, cp, -cy * sp];
        let units = self.distance * 2. * (FOV * 0.5).tan() / f64::from(viewport.y);
        let focus = std::array::from_fn(|i| {
            self.focus[i] + (-f64::from(delta.x) * right[i] + f64::from(delta.y) * up[i]) * units
        });
        if !focus.iter().all(|v| v.is_finite()) {
            return Err(StaticRenderError::NonFinite);
        }
        self.focus = focus;
        Ok(())
    }
    pub fn camera(&self, viewport: Vec2) -> Result<StaticCamera, StaticRenderError> {
        self.camera_with_minimum_far(viewport, 0.)
    }
    /// Extends the clip volume for editor guides without changing observation or author state.
    pub fn camera_with_minimum_far(
        &self,
        viewport: Vec2,
        minimum_far: f64,
    ) -> Result<StaticCamera, StaticRenderError> {
        if !minimum_far.is_finite() || !(0. ..=1e12).contains(&minimum_far) {
            return Err(StaticRenderError::NonFinite);
        }
        let aspect = aspect(viewport)? as f32;
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        let offset = [sy * cp, sp, cy * cp];
        let eye = Point3::new(
            (offset[0] * self.distance) as f32,
            (offset[1] * self.distance) as f32,
            (offset[2] * self.distance) as f32,
        );
        let near = (self.distance * 1e-4).max(1e-5) as f32;
        let center_offset: [f64; 3] = std::array::from_fn(|i| self.scene_center[i] - self.focus[i]);
        let center_distance = center_offset[0]
            .hypot(center_offset[1])
            .hypot(center_offset[2]);
        let far = (center_distance + self.distance + self.scene_radius * 4.)
            .max(near as f64 * 10.)
            .max(minimum_far) as f32;
        if !far.is_finite() {
            return Err(StaticRenderError::NonFinite);
        }
        let matrix = Mat4::perspective_rh(FOV as f32, aspect, near, far)
            .mul_mat4(&Mat4::look_at_rh(eye, Point3::new(0., 0., 0.), Vec3::Y));
        if !matrix.is_finite() {
            return Err(StaticRenderError::NonFinite);
        }
        Ok(StaticCamera {
            view_projection: matrix.to_cols_array_2d(),
            origin: self.focus,
            forward: offset.map(|v| -v),
        })
    }
}
fn finite_delta(delta: Vec2) -> Result<(), StaticRenderError> {
    if delta.x.is_finite() && delta.y.is_finite() {
        Ok(())
    } else {
        Err(StaticRenderError::NonFinite)
    }
}
fn aspect(viewport: Vec2) -> Result<f64, StaticRenderError> {
    if viewport.x.is_finite() && viewport.y.is_finite() && viewport.x > 0. && viewport.y > 0. {
        let ratio = f64::from(viewport.x) / f64::from(viewport.y);
        if (ratio as f32).is_finite() && (ratio as f32) > 0. {
            Ok(ratio)
        } else {
            Err(StaticRenderError::NonFinite)
        }
    } else {
        Err(StaticRenderError::NonFinite)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fit_rebases_large_world_and_keeps_all_corners_inside_both_aspects() {
        let bounds = WorldBounds {
            min: [1e12 - 2., -1., -3.],
            max: [1e12 + 2., 1., 3.],
        };
        for viewport in [Vec2::new(800., 400.), Vec2::new(200., 700.)] {
            let mut orbit = OrbitCamera::default();
            orbit.fit(Some(bounds), viewport).unwrap();
            assert_eq!(orbit.focus(), [1e12, 0., 0.]);
            let camera = orbit.camera(viewport).unwrap();
            for mask in 0..8 {
                let point: [f32; 4] = std::array::from_fn(|i| {
                    if i == 3 {
                        1.
                    } else {
                        (if mask & (1 << i) == 0 {
                            bounds.min[i]
                        } else {
                            bounds.max[i]
                        } - camera.origin[i]) as f32
                    }
                });
                let clip: [f32; 4] = std::array::from_fn(|row| {
                    (0..4)
                        .map(|col| camera.view_projection[col][row] * point[col])
                        .sum()
                });
                assert!(clip[3] > 0.);
                assert!(clip[0].abs() < clip[3] && clip[1].abs() < clip[3]);
                assert!((0. ..=clip[3]).contains(&clip[2]));
            }
        }
    }
    #[test]
    fn controls_remain_finite_and_bad_inputs_leave_camera_unchanged() {
        let size = Vec2::new(640., 480.);
        let mut orbit = OrbitCamera::default();
        orbit.rotate(Vec2::new(f32::MAX, f32::MAX)).unwrap();
        orbit.zoom(f32::MAX).unwrap();
        orbit.pan(Vec2::new(4., -8.), size).unwrap();
        assert!(orbit.camera(size).is_ok());
        let before = orbit;
        assert!(orbit.rotate(Vec2::new(f32::NAN, 0.)).is_err());
        assert!(orbit.zoom(f32::INFINITY).is_err());
        assert!(orbit.pan(Vec2::ZERO, Vec2::ZERO).is_err());
        assert!(
            orbit
                .fit(
                    Some(WorldBounds {
                        min: [-1e308; 3],
                        max: [1e308; 3]
                    }),
                    size
                )
                .is_err()
        );
        assert_eq!(orbit, before);
    }
    #[test]
    fn pan_then_rotate_keeps_original_scene_inside_far_plane() {
        let size = Vec2::new(640., 480.);
        let mut orbit = OrbitCamera::default();
        orbit
            .fit(
                Some(WorldBounds {
                    min: [-1.; 3],
                    max: [1.; 3],
                }),
                size,
            )
            .unwrap();
        orbit.pan(Vec2::new(-1092.01465, 0.), size).unwrap();
        orbit.rotate(Vec2::new(-196.34955, -50.)).unwrap();
        let camera = orbit.camera(size).unwrap();
        let world = [
            -camera.origin[0] as f32,
            -camera.origin[1] as f32,
            -camera.origin[2] as f32,
            1.,
        ];
        let point: [f32; 4] = std::array::from_fn(|row| {
            (0..4)
                .map(|col| camera.view_projection[col][row] * world[col])
                .sum()
        });
        assert!(point[3] > 0. && point[0].abs() < point[3] && point[1].abs() < point[3]);
        assert!(point[2] >= 0. && point[2] <= point[3]);
    }
}
