//! Transient editor camera controls. They never edit a Scene author document.
use super::{StaticCamera, StaticRenderError};
use cell_3d::projection::WorldBounds;
use math::{PanInertia, Vec2, Vec4, core::Mat4};

const MIN_DISTANCE: f64 = 1e-4;
const MAX_DISTANCE: f64 = 1e9;
const FOV: f64 = 50. * std::f64::consts::PI / 180.;

/// Projection is observation state, never a Scene author property.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CameraProjection {
    #[default]
    Perspective,
    Orthographic,
}

/// Right-handed, Y-up standard views; names describe the side of the object facing the eye.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StandardView {
    Top,
    Bottom,
    Right,
    Left,
    Front,
    Back,
}
impl StandardView {
    pub const ALL: [Self; 6] = [
        Self::Right,
        Self::Left,
        Self::Top,
        Self::Bottom,
        Self::Front,
        Self::Back,
    ];
    pub fn opposite(self) -> Self {
        match self {
            Self::Top => Self::Bottom,
            Self::Bottom => Self::Top,
            Self::Right => Self::Left,
            Self::Left => Self::Right,
            Self::Front => Self::Back,
            Self::Back => Self::Front,
        }
    }
    fn angles(self) -> (f64, f64) {
        use std::f64::consts::{FRAC_PI_2, PI};
        match self {
            Self::Top => (0., FRAC_PI_2),
            Self::Bottom => (0., -FRAC_PI_2),
            Self::Right => (FRAC_PI_2, 0.),
            Self::Left => (-FRAC_PI_2, 0.),
            Self::Front => (0., 0.),
            Self::Back => (PI, 0.),
        }
    }
}

/// World-space unit vectors. Back points from focus toward the eye.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraBasis {
    pub right: [f64; 3],
    pub up: [f64; 3],
    pub back: [f64; 3],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OrbitCamera {
    focus: [f64; 3],
    yaw: f64,
    pitch: f64,
    distance: f64,
    scene_radius: f64,
    scene_center: [f64; 3],
    pan_inertia: PanInertia,
    projection: CameraProjection,
    standard: Option<StandardView>,
    inherited_basis: Option<CameraBasis>,
    field_of_view: f64,
    inherited_clip: Option<(f64, f64)>,
    orthographic_height_per_distance: Option<f64>,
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
            pan_inertia: PanInertia::default(),
            projection: CameraProjection::Perspective,
            standard: None,
            inherited_basis: None,
            field_of_view: FOV,
            inherited_clip: None,
            orthographic_height_per_distance: None,
        }
    }
}
impl OrbitCamera {
    /// Create a disposable observer from a displayed optical pose. No author data is modified.
    pub fn from_view_pose(
        eye: [f64; 3],
        basis: CameraBasis,
        distance: f64,
        projection: CameraProjection,
        field_of_view: f64,
        visible_height: f64,
        clip: [f64; 2],
    ) -> Result<Self, StaticRenderError> {
        let [near, far] = clip;
        if !eye
            .iter()
            .chain(basis.right.iter())
            .chain(basis.up.iter())
            .chain(basis.back.iter())
            .all(|v| v.is_finite())
            || !distance.is_finite()
            || !(MIN_DISTANCE..=MAX_DISTANCE).contains(&distance)
            || !field_of_view.is_finite()
            || !(0.01..std::f64::consts::PI - 0.01).contains(&field_of_view)
            || !visible_height.is_finite()
            || visible_height <= 0.
            || !near.is_finite()
            || !far.is_finite()
            || near <= 0.
            || far <= near
        {
            return Err(StaticRenderError::NonFinite);
        }
        let dot = |a: [f64; 3], b: [f64; 3]| (0..3).map(|i| a[i] * b[i]).sum::<f64>();
        if [basis.right, basis.up, basis.back]
            .iter()
            .any(|v| (dot(*v, *v) - 1.).abs() > 1e-6)
            || dot(basis.right, basis.up).abs() > 1e-6
            || dot(basis.right, basis.back).abs() > 1e-6
            || dot(basis.up, basis.back).abs() > 1e-6
        {
            return Err(StaticRenderError::NonFinite);
        }
        let mut result = Self::default();
        result.distance = distance;
        result.focus = std::array::from_fn(|i| eye[i] - basis.back[i] * distance);
        result.scene_center = result.focus;
        result.projection = projection;
        result.field_of_view = field_of_view;
        result.orthographic_height_per_distance = if projection == CameraProjection::Orthographic {
            Some(visible_height / distance)
        } else {
            None
        };
        result.inherited_basis = Some(basis);
        result.inherited_clip = Some((near, far));
        Ok(result)
    }
    /// Freeze the displayed clip policy and discard input inertia while retaining exact
    /// pivot, bounds and standard-view metadata for a new disposable run.
    pub fn frozen_for_run(self, minimum_far: f64) -> Result<Self, StaticRenderError> {
        if !minimum_far.is_finite() || !(0. ..=1e12).contains(&minimum_far) {
            return Err(StaticRenderError::NonFinite);
        }
        let mut result = self;
        result.inherited_clip = Some(self.clip_range(minimum_far));
        result.pan_inertia.cancel();
        Ok(result)
    }
    /// Adjust a perspective observer while retaining its fitted scene bounds and
    /// horizontal pivot. Inputs are absolute angles in radians and scene units.
    pub fn set_orbit_parameters(
        &mut self,
        yaw: f64,
        pitch: f64,
        distance: f64,
        focus_height: f64,
        field_of_view: f64,
    ) -> Result<(), StaticRenderError> {
        use std::f64::consts::{FRAC_PI_2, PI, TAU};
        if !yaw.is_finite()
            || !(-FRAC_PI_2..=FRAC_PI_2).contains(&pitch)
            || !(MIN_DISTANCE..=MAX_DISTANCE).contains(&distance)
            || !focus_height.is_finite()
            || !(0.01..PI - 0.01).contains(&field_of_view)
        {
            return Err(StaticRenderError::NonFinite);
        }
        self.inherited_basis = None;
        self.standard = None;
        self.projection = CameraProjection::Perspective;
        self.yaw = yaw.rem_euclid(TAU);
        self.pitch = pitch;
        self.distance = distance;
        self.focus[1] = focus_height;
        self.field_of_view = field_of_view;
        self.pan_inertia.cancel();
        Ok(())
    }

    pub fn field_of_view(&self) -> f64 {
        self.field_of_view
    }
    pub fn clip_range(&self, minimum_far: f64) -> (f64, f64) {
        if let Some((near, far)) = self.inherited_clip {
            return (near, far.max(minimum_far));
        }
        let near = (self.distance * 1e-4).max(1e-5);
        let center_offset: [f64; 3] = std::array::from_fn(|i| self.scene_center[i] - self.focus[i]);
        let center_distance = center_offset[0]
            .hypot(center_offset[1])
            .hypot(center_offset[2]);
        (
            near,
            (center_distance + self.distance + self.scene_radius * 4.)
                .max(near * 10.)
                .max(minimum_far),
        )
    }
    pub fn focus(&self) -> [f64; 3] {
        self.focus
    }
    pub fn distance(&self) -> f64 {
        self.distance
    }

    pub fn projection(&self) -> CameraProjection {
        self.projection
    }
    pub fn standard_view(&self) -> Option<StandardView> {
        self.standard
    }
    pub fn set_standard_view(&mut self, view: StandardView) {
        self.pan_inertia.cancel();
        self.inherited_basis = None;
        (self.yaw, self.pitch) = view.angles();
        self.standard = Some(view);
        self.projection = CameraProjection::Orthographic;
    }
    /// Preserve focus and the visible height at the focus plane across projection changes.
    pub fn toggle_projection(&mut self) {
        self.pan_inertia.cancel();
        self.projection = match self.projection {
            CameraProjection::Perspective => CameraProjection::Orthographic,
            CameraProjection::Orthographic => CameraProjection::Perspective,
        };
    }
    pub fn visible_height(&self) -> f64 {
        if self.projection == CameraProjection::Orthographic
            && let Some(scale) = self.orthographic_height_per_distance
        {
            return self.distance * scale;
        }
        self.distance * 2. * (self.field_of_view * 0.5).tan()
    }
    pub fn basis(&self) -> CameraBasis {
        if let Some(basis) = self.inherited_basis {
            return basis;
        }
        if let Some(view) = self.standard {
            let (right, up, back) = match view {
                StandardView::Top => ([1., 0., 0.], [0., 0., -1.], [0., 1., 0.]),
                StandardView::Bottom => ([1., 0., 0.], [0., 0., 1.], [0., -1., 0.]),
                StandardView::Right => ([0., 0., -1.], [0., 1., 0.], [1., 0., 0.]),
                StandardView::Left => ([0., 0., 1.], [0., 1., 0.], [-1., 0., 0.]),
                StandardView::Front => ([1., 0., 0.], [0., 1., 0.], [0., 0., 1.]),
                StandardView::Back => ([-1., 0., 0.], [0., 1., 0.], [0., 0., -1.]),
            };
            return CameraBasis { right, up, back };
        }
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        CameraBasis {
            right: [cy, 0., -sy],
            up: [-sy * sp, cp, -cy * sp],
            back: [sy * cp, sp, cy * cp],
        }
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
            self.focus = [0.; 3];
            self.distance = 5.;
            self.scene_radius = 1.;
            self.scene_center = [0.; 3];
            self.pan_inertia.cancel();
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
        let angle =
            (self.field_of_view * 0.5).min(((self.field_of_view * 0.5).tan() * aspect).atan());
        let distance = radius
            / match self.projection {
                CameraProjection::Perspective => angle.sin(),
                CameraProjection::Orthographic => (self.field_of_view * 0.5).tan() * aspect.min(1.),
            }
            * 1.15;
        if !distance.is_finite() || distance > MAX_DISTANCE {
            return Err(StaticRenderError::Budget("orbit camera scene extent"));
        }
        self.focus = focus;
        self.distance = distance.max(MIN_DISTANCE);
        self.scene_radius = radius;
        self.scene_center = focus;
        self.pan_inertia.cancel();
        Ok(())
    }
    pub fn rotate(&mut self, delta: Vec2) -> Result<(), StaticRenderError> {
        finite_delta(delta)?;
        self.pan_inertia.cancel();
        if delta == Vec2::ZERO {
            return Ok(());
        }
        self.standard = None;
        if let Some(mut basis) = self.inherited_basis {
            let rotate = |v: [f64; 3], axis: [f64; 3], angle: f64| {
                let (s, c) = angle.sin_cos();
                let dot = (0..3).map(|i| v[i] * axis[i]).sum::<f64>();
                let cross = [
                    axis[1] * v[2] - axis[2] * v[1],
                    axis[2] * v[0] - axis[0] * v[2],
                    axis[0] * v[1] - axis[1] * v[0],
                ];
                std::array::from_fn(|i| v[i] * c + cross[i] * s + axis[i] * dot * (1. - c))
            };
            let yaw = -f64::from(delta.x) * 0.008;
            basis.right = rotate(basis.right, basis.up, yaw);
            basis.back = rotate(basis.back, basis.up, yaw);
            let pitch = -f64::from(delta.y) * 0.008;
            basis.up = rotate(basis.up, basis.right, pitch);
            basis.back = rotate(basis.back, basis.right, pitch);
            self.inherited_basis = Some(basis);
            return Ok(());
        }
        self.projection = CameraProjection::Perspective;
        self.yaw = (self.yaw - f64::from(delta.x) * 0.008).rem_euclid(std::f64::consts::TAU);
        self.pitch = (self.pitch + f64::from(delta.y) * 0.008).clamp(
            -std::f64::consts::FRAC_PI_2 + 1e-6,
            std::f64::consts::FRAC_PI_2 - 1e-6,
        );
        Ok(())
    }
    pub fn zoom(&mut self, logical_delta: f32) -> Result<(), StaticRenderError> {
        if !logical_delta.is_finite() {
            return Err(StaticRenderError::NonFinite);
        }
        self.pan_inertia.cancel();
        let factor = (-f64::from(logical_delta).clamp(-1000., 1000.) * 0.002).exp();
        self.distance = (self.distance * factor).clamp(MIN_DISTANCE, MAX_DISTANCE);
        Ok(())
    }
    pub fn pan(&mut self, delta: Vec2, viewport: Vec2) -> Result<(), StaticRenderError> {
        self.apply_pan(delta, viewport)?;
        self.pan_inertia.cancel();
        Ok(())
    }

    /// Applies a pan and seeds a short release tail for trackpad/mouse direct manipulation.
    pub fn pan_inertial(
        &mut self,
        delta: Vec2,
        viewport: Vec2,
        dt_seconds: f32,
    ) -> Result<(), StaticRenderError> {
        self.apply_pan(delta, viewport)?;
        self.pan_inertia.push(delta, dt_seconds);
        Ok(())
    }

    /// Advances the release tail in screen pixels. Returns whether another frame is active.
    pub fn tick_pan_inertia(
        &mut self,
        viewport: Vec2,
        dt_seconds: f32,
    ) -> Result<bool, StaticRenderError> {
        let delta = self.pan_inertia.advance(dt_seconds);
        if delta != Vec2::ZERO {
            self.apply_pan(delta, viewport)?;
        }
        Ok(self.pan_inertia.is_active())
    }

    pub fn cancel_pan_inertia(&mut self) {
        self.pan_inertia.cancel();
    }

    pub fn pan_inertia_active(&self) -> bool {
        self.pan_inertia.is_active()
    }

    fn apply_pan(&mut self, delta: Vec2, viewport: Vec2) -> Result<(), StaticRenderError> {
        finite_delta(delta)?;
        aspect(viewport)?;
        let CameraBasis { right, up, .. } = self.basis();
        let units = self.visible_height() / f64::from(viewport.y);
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
        let CameraBasis {
            right,
            up,
            back: offset,
        } = self.basis();
        let (near, far) = self.clip_range(minimum_far);
        let near = near as f32;
        let far = far as f32;
        if !far.is_finite() {
            return Err(StaticRenderError::NonFinite);
        }
        // Build from the authoritative basis, including exact pole views. Translation is
        // rebased at focus, so neither large world origins nor near-pole look-at degrade it.
        let view = Mat4::from_cols(
            Vec4::new(right[0] as f32, up[0] as f32, offset[0] as f32, 0.),
            Vec4::new(right[1] as f32, up[1] as f32, offset[1] as f32, 0.),
            Vec4::new(right[2] as f32, up[2] as f32, offset[2] as f32, 0.),
            Vec4::new(0., 0., -self.distance as f32, 1.),
        );
        let projection = match self.projection {
            CameraProjection::Perspective => {
                Mat4::perspective_rh(self.field_of_view as f32, aspect, near, far)
            }
            CameraProjection::Orthographic => {
                let half_height = (self.visible_height() * 0.5) as f32;
                Mat4::orthographic_rh(
                    -half_height * aspect,
                    half_height * aspect,
                    -half_height,
                    half_height,
                    near,
                    far,
                )
            }
        };
        let matrix = projection.mul_mat4(&view);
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
    fn clip(camera: StaticCamera, point: [f64; 3]) -> [f32; 3] {
        let world = [point[0] as f32, point[1] as f32, point[2] as f32, 1.];
        let c: [f32; 4] = std::array::from_fn(|r| {
            (0..4)
                .map(|i| camera.view_projection[i][r] * world[i])
                .sum()
        });
        [c[0] / c[3], c[1] / c[3], c[2] / c[3]]
    }
    #[test]
    fn numeric_orbit_edits_preserve_fitted_bounds_and_reject_invalid_input() {
        let mut orbit = OrbitCamera::default();
        let screen = Vec2::new(800., 600.);
        orbit
            .fit(
                Some(WorldBounds {
                    min: [-20., 10., 5.],
                    max: [30., 90., 35.],
                }),
                screen,
            )
            .unwrap();
        let initial = orbit;
        orbit.set_orbit_parameters(1., 0.25, 5., 12., 0.8).unwrap();
        assert_eq!(orbit.focus(), [initial.focus()[0], 12., initial.focus()[2]]);
        assert_eq!((orbit.field_of_view(), orbit.distance()), (0.8, 5.));
        assert_eq!(
            (orbit.scene_radius, orbit.scene_center),
            (initial.scene_radius, initial.scene_center)
        );
        let edited = orbit;
        assert!(orbit.set_orbit_parameters(0., 0., 0., 0., 0.8).is_err());
        assert_eq!(orbit, edited);
        assert!(orbit.camera(screen).is_ok());
    }

    #[test]
    fn six_standard_views_have_exact_basis_and_continuous_projection_scale() {
        let size = Vec2::new(800., 600.);
        for view in StandardView::ALL {
            let mut orbit = OrbitCamera::default();
            orbit.set_standard_view(view);
            let basis = orbit.basis();
            let ortho = orbit.camera(size).unwrap();
            let center = clip(ortho, [0.; 3]);
            assert!(
                center[0].abs() < 1e-6 && center[1].abs() < 1e-6 && (0. ..=1.).contains(&center[2])
            );
            let right = clip(ortho, basis.right);
            let up = clip(ortho, basis.up);
            assert!(right[0] > 0. && right[1].abs() < 1e-6 && up[1] > 0. && up[0].abs() < 1e-6);
            orbit.toggle_projection();
            let perspective = orbit.camera(size).unwrap();
            for point in [basis.right, basis.up] {
                let a = clip(ortho, point);
                let b = clip(perspective, point);
                assert!((a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6);
            }
            orbit.toggle_projection();
            let before = orbit;
            orbit.rotate(Vec2::ZERO).unwrap();
            assert_eq!(orbit, before);
            assert!(orbit.rotate(Vec2::new(f32::NAN, 0.)).is_err());
            assert_eq!(orbit, before);
            orbit.pan(Vec2::new(20., -30.), size).unwrap();
            let units = before.visible_height() / f64::from(size.y);
            for i in 0..3 {
                assert!(
                    (orbit.focus[i] - (-20. * basis.right[i] - 30. * basis.up[i]) * units).abs()
                        < 1e-9
                );
            }
            let height = orbit.visible_height();
            orbit.zoom(120.).unwrap();
            assert!(orbit.visible_height() < height);
            orbit
                .fit(
                    Some(WorldBounds {
                        min: [-2.; 3],
                        max: [2.; 3],
                    }),
                    size,
                )
                .unwrap();
            assert_eq!(orbit.standard_view(), Some(view));
            assert_eq!(orbit.projection(), CameraProjection::Orthographic);
            orbit.fit(None, size).unwrap();
            assert_eq!(orbit.standard_view(), Some(view));
            let focus = orbit.focus();
            let distance = orbit.distance();
            orbit.rotate(Vec2::new(1., 1.)).unwrap();
            assert_eq!(orbit.projection(), CameraProjection::Perspective);
            assert_eq!(orbit.standard_view(), None);
            assert_eq!(orbit.focus(), focus);
            assert_eq!(orbit.distance(), distance);
            assert!(orbit.camera(size).is_ok());
            for i in 0..3 {
                assert!((orbit.basis().back[i] - basis.back[i]).abs() < 0.02);
            }
        }
    }
    #[test]
    fn large_orthographic_camera_supports_grid_inverse_and_parallel_rays() {
        let size = Vec2::new(800., 600.);
        for view in StandardView::ALL {
            let mut orbit = OrbitCamera::default();
            orbit.set_standard_view(view);
            orbit
                .fit(
                    Some(WorldBounds {
                        min: [1e12 - 1.; 3],
                        max: [1e12 + 1.; 3],
                    }),
                    size,
                )
                .unwrap();
            orbit.zoom(-1e6).unwrap();
            for _ in 0..10 {
                orbit.zoom(-1e6).unwrap();
            }
            let camera = orbit.camera_with_minimum_far(size, 4e10).unwrap();
            let mut environment = super::super::StaticEnvironment::editor(size, orbit.distance());
            environment.plane = match view {
                StandardView::Top | StandardView::Bottom => super::super::GridPlane::Xz,
                StandardView::Left | StandardView::Right => super::super::GridPlane::Yz,
                _ => super::super::GridPlane::Xy,
            };
            assert!(environment.prepare(camera, (800, 600)).is_ok());
            let cols = camera
                .view_projection
                .map(|v| Vec4::new(v[0], v[1], v[2], v[3]));
            let inverse = Mat4::from_cols(cols[0], cols[1], cols[2], cols[3])
                .try_inverse()
                .unwrap();
            for (x, y) in [(-1., -1.), (0., 0.), (1., 1.)] {
                let a = inverse.mul_vec4(Vec4::new(x, y, 0., 1.));
                let b = inverse.mul_vec4(Vec4::new(x, y, 0.999, 1.));
                let delta = [
                    f64::from(b.x - a.x),
                    f64::from(b.y - a.y),
                    f64::from(b.z - a.z),
                ];
                let length = delta[0].hypot(delta[1]).hypot(delta[2]);
                for (delta, forward) in delta.into_iter().zip(camera.forward) {
                    assert!((delta / length - forward).abs() < 1e-6);
                }
            }
        }
    }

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
    fn inertial_pan_continues_after_release_and_decays_to_rest() {
        let size = Vec2::new(800., 600.);
        let mut orbit = OrbitCamera::default();
        let before = orbit.focus();
        orbit
            .pan_inertial(Vec2::new(30., -12.), size, 1. / 60.)
            .unwrap();
        let direct = orbit.focus();
        assert!(orbit.tick_pan_inertia(size, 1. / 60.).unwrap());
        assert_ne!(orbit.focus(), direct);
        assert_ne!(orbit.focus(), before);
        for _ in 0..120 {
            orbit.tick_pan_inertia(size, 1. / 60.).unwrap();
        }
        assert!(!orbit.pan_inertia_active());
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
        orbit.pan(Vec2::new(-1_092.014_6, 0.), size).unwrap();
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
